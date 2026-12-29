import type { CloudWord } from "./insights";
export interface Mark {
  index: number;
  x: number;
  y: number;
  w: number;
  h: number;
  size: number;
  ratio: number;
  vertical: boolean;
}
const clamp = (x: number, a: number, b: number) => Math.max(a, Math.min(b, x));

// Keep maximal free rectangles. Adjacent free areas can overlap, so a long
// label can still span more than one of the gaps left by earlier labels.
type Gap = { left: number; top: number; right: number; bottom: number };
function occupy(gaps: Gap[], box: Gap, minSide: number) {
  const next: Gap[] = [];
  for (const space of gaps) {
    if (
      box.left >= space.right ||
      box.right <= space.left ||
      box.top >= space.bottom ||
      box.bottom <= space.top
    ) {
      next.push(space);
      continue;
    }
    if (box.left - space.left >= minSide) next.push({ ...space, right: box.left });
    if (space.right - box.right >= minSide) next.push({ ...space, left: box.right });
    if (box.top - space.top >= minSide) next.push({ ...space, bottom: box.top });
    if (space.bottom - box.bottom >= minSide) next.push({ ...space, top: box.bottom });
  }
  // Only the largest enclosing gaps can introduce new placement options.
  const contains = (outer: Gap, inner: Gap) =>
    outer.left <= inner.left &&
    outer.right >= inner.right &&
    outer.top <= inner.top &&
    outer.bottom >= inner.bottom;
  return next.filter((a, i) => !next.some((b, j) => contains(b, a) && (j < i || !contains(a, b))));
}

const minSize = 11.5;
const boxWidth = (em: number, size: number) => Math.ceil(em * size + 4);
const boxHeight = (size: number) => Math.ceil(size * 1.13 + 1);

type Term = Pick<Mark, "size" | "ratio"> & { em: number; group: number; uprightChars: number };

// Relative anchors for the most frequent words. Smaller neighbors follow
// the color of their co-occurrence group more loosely, toward the perimeter.
const heads = [
  [0.5, 0.49],
  [0.327, 0.432],
  [0.55, 0.67],
  [0.615, 0.307],
  [0.313, 0.611],
  [0.705, 0.505],
  [0.394, 0.278],
];
const centers = [
  [0.36, 0.38],
  [0.52, 0.69],
  [0.62, 0.34],
];

function align(target: number, lo: number, hi: number, minimum: number) {
  if (target - lo < minimum || hi - target < minimum) return target - lo <= hi - target ? lo : hi;
  return Math.round(target);
}

export function layoutWords(
  words: CloudWord[],
  width: number,
  height: number,
  measure: (word: string) => number,
) {
  if (width <= 0 || height <= 0 || !words.length) return [];
  const peak = words[0].count;
  const floor = words[words.length - 1].count;
  const terms: Term[] = words.map((word, index) => {
    const em = measure(word.text);
    const strength = (word.count - floor) / Math.max(1, peak - floor);
    // Keep the main labels, Latin names and mixed scripts on one line.
    const uprightChars = index >= 3 && /^[\u4e00-\u9fff]{2,3}$/u.test(word.text) ? word.text.length : 0;
    return {
      em,
      size: 11.05 + 29 * strength ** 1.58,
      group: word.group,
      ratio: word.count / peak,
      uprightChars,
    };
  });
  const pixels = width * height;
  const visible = terms.slice(0, Math.ceil(pixels / 800));
  const area = visible.reduce((sum, { em, size }) => sum + boxWidth(em, size) * boxHeight(size), 0);
  // Reserve the corners and account for the actual mix of long and short words.
  const fill = 0.705 + 0.06 * Math.min(1, pixels / 250000);
  const scale = clamp(Math.sqrt((fill * pixels) / area), 0.74, 2.45);
  const marks = pack(terms, width, height, scale, 1.13);
  // A few long labels can leave narrow holes. Give the outer words a
  // little more room before dropping high-frequency terms.
  const target = Math.min(terms.length, Math.floor(pixels / 900));
  if (marks.length >= target) return marks;
  const tighter = scale * clamp(Math.sqrt(marks.length / target), 0.9, 0.96);
  const retry = pack(terms, width, height, tighter, 1.18);
  return retry.length > marks.length ? retry : marks;
}

function pack(terms: Term[], width: number, height: number, scale: number, limit: number) {
  const minSide = boxHeight(minSize);
  const marks: Mark[] = [];
  const columns: Mark[] = [];
  let gaps: Gap[] = [{ left: 0, top: 0, right: width, bottom: height }];

  for (const [index, term] of terms.entries()) {
    if (!gaps.length) break;
    const { em, group, ratio, uprightChars } = term;
    const size = clamp(term.size * scale, minSize, Math.min(80, (width * 0.48) / em));
    const [ax, ay] = heads[index] ?? centers[group] ?? [0.5, 0.5];

    let choice: Mark | undefined;
    let best = Infinity;
    // Aim for two columns in seven words, with a horizontal fallback in shallow gaps.
    const preferVertical = columns.length < Math.floor(((marks.length + 1) * 2) / 7);
    for (const vertical of uprightChars ? [false, true] : [false]) {
      const w = vertical ? boxHeight(size) : boxWidth(em, size);
      const h = vertical ? boxWidth(uprightChars, size) : boxHeight(size);
      const tx = width * ax - w / 2,
        ty = height * ay - h / 2;
      for (const gap of gaps) {
        if (gap.right - gap.left < w || gap.bottom - gap.top < h) continue;
        const cx = align(tx, gap.left, gap.right - w, minSide) + w / 2;
        const cy = align(ty, gap.top, gap.bottom - h, minSide) + h / 2;
        const x = cx / width,
          y = cy / height;
        // Use a rounded contour instead of packing right into the four
        // corners. Account for part of each label’s extent so longer
        // labels can still sit near the perimeter.
        const dx = Math.abs(2 * x - 1) + (0.48 * w) / width;
        const dy = Math.abs(2 * y - 1) + (0.48 * h) / height;
        const outline = dx ** 2.38 + dy ** 2.38;
        if (outline > limit) continue;
        const cost =
          (x - ax) ** 2 +
          (y - ay) ** 2 +
          (index < heads.length ? 0 : 0.19 * outline) +
          (vertical === preferVertical ? 0 : 0.1);
        if (cost >= best) continue;
        // Two adjacent columns can look like two unrelated horizontal words.
        if (
          vertical &&
          columns.some(
            (m) =>
              Math.abs(m.x - cx) < (m.w + w) / 2 + 1.5 * size &&
              Math.abs(m.y - cy) < (m.h + h) / 2 + 0.45 * size,
          )
        )
          continue;
        best = cost;
        choice = { index, x: cx, y: cy, w, h, size, ratio, vertical };
      }
    }
    if (!choice) continue;
    marks.push(choice);
    if (choice.vertical) columns.push(choice);
    const { x, y, w, h } = choice;
    gaps = occupy(gaps, { left: x - w / 2, top: y - h / 2, right: x + w / 2, bottom: y + h / 2 }, minSide);
  }
  return marks;
}

export function focusWords(
  words: CloudWord[],
  base: Mark[],
  selected: number,
  width: number,
  height: number,
) {
  const head = base.find((m) => m.index === selected);
  if (!head) return { marks: base, links: [] };
  const visible = new Set(base.map((m) => m.index));
  const links = words[selected].links.filter(([i]) => visible.has(i)).slice(0, 5);
  const group = new Set([selected, ...links.map(([i]) => i)]);
  const focus = base.filter((m) => group.has(m.index));
  // Stretch the group uniformly along each axis. A scale >= 1 preserves
  // separation. Clamp translation by the actual size of every label.
  function axis(pos: "x" | "y", size: "w" | "h", length: number) {
    const coords = focus.map((m) => m[pos]);
    const low = Math.min(...coords),
      high = Math.max(...coords);
    const scale = clamp(
      (length - Math.max(...focus.map((m) => m[size])) - 8) / Math.max(1, high - low),
      1,
      2.65,
    );
    const delta = clamp(
      (length - (low + high) * scale) / 2,
      Math.max(...focus.map((m) => m[size] / 2 - m[pos] * scale)),
      Math.min(...focus.map((m) => length - m[size] / 2 - m[pos] * scale)),
    );
    return (m: Mark) => m[pos] * scale + delta;
  }
  const x = axis("x", "w", width),
    y = axis("y", "h", height);
  return { marks: base.map((m) => (group.has(m.index) ? { ...m, x: x(m), y: y(m) } : m)), links };
}
