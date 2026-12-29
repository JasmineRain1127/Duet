import AppKit
import Foundation

// The webview never receives a path, a bookmark, or PINland preferences.
private let home = FileManager.default.homeDirectoryForCurrentUser
private let quotaFile = home.appendingPathComponent(
    "Library/Containers/com.zeenzhao.pinland/Data/Library/Preferences/com.zeenzhao.pinland.plist")
private let bookmarkFile = home.appendingPathComponent(".duet/pinland.bookmark")

private func allowed(_ url: URL) -> Bool {
    url.isFileURL && url.standardizedFileURL.path == quotaFile.path
        && url.resolvingSymlinksInPath().path == quotaFile.path
}

private func persist(_ url: URL) throws {
    let bookmark = try url.bookmarkData(
        options: [.withSecurityScope, .securityScopeAllowOnlyReadAccess],
        includingResourceValuesForKeys: nil, relativeTo: nil)
    try bookmark.write(to: bookmarkFile, options: .atomic)
    try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: bookmarkFile.path)
}

// Only invoke on the AppKit main thread, in response to an explicit user action.
@_cdecl("duet_choose_pinland")
public func choosePinland(
    _ context: UnsafeMutableRawPointer,
    _ finish: @escaping @convention(c) (UnsafeMutableRawPointer, Int32) -> Void
) {
    let panel = NSOpenPanel()
    panel.title = "连接 PINland"
    panel.message = "请选择 com.zeenzhao.pinland.plist。Duet 只读取反重力额度并记住授权。"
    panel.prompt = "只读连接"
    panel.allowsMultipleSelection = false
    panel.canChooseDirectories = false
    panel.canChooseFiles = true
    panel.resolvesAliases = false
    panel.directoryURL = quotaFile.deletingLastPathComponent()
    NSApp.activate(ignoringOtherApps: true)
    // A nested runModal() stalls Tao's startup event loop. Return to the
    // main loop before waiting for the user, including on first launch.
    panel.begin { response in
        guard response == .OK, let url = panel.url else { return finish(context, 0) }
        guard allowed(url) else { return finish(context, -1) }
        do {
            try persist(url)
            finish(context, 1)
        } catch {
            finish(context, -2)
        }
    }
}

typealias Record = [String: Any]

// Extract just the Antigravity report. The parent plist can contain unrelated
// application preferences and must never be copied to logs, Rust, or WebKit.
func pinlandReport(_ data: Data) throws -> Data? {
    guard let prefs = try PropertyListSerialization.propertyList(from: data, format: nil) as? Record,
          let entry = prefs["agentUsageLastSuccess.v1"] else { return nil }
    let item: Any
    if let bytes = entry as? Data {
        item = try JSONSerialization.jsonObject(with: bytes)
    } else if let text = entry as? String {
        item = try JSONSerialization.jsonObject(with: Data(text.utf8))
    } else {
        item = entry
    }
    let dict = item as? Record
    let list = dict?.values.compactMap { $0 as? Record } ?? (item as? [Record] ?? [])
    guard let agy = dict?["antigravity"] as? Record
            ?? list.first(where: { $0["provider"] as? String == "antigravity" }) else { return nil }
    let fields = ["provider", "status", "account_scope", "accountScope", "updatedAt", "updated_at", "windows"]
    let report = agy.filter { fields.contains($0.key) }
    return try JSONSerialization.data(withJSONObject: report)
}

// Returns an owned NUL-terminated report. Empty means no report, nil means
// lost access. Use a fresh file handle every time, as cfprefsd replaces files.
@_cdecl("duet_read_pinland")
public func readPinland() -> UnsafeMutablePointer<CChar>? {
    autoreleasepool {
        do {
            let bookmark = try Data(contentsOf: bookmarkFile)
            var stale = false
            let url = try URL(resolvingBookmarkData: bookmark,
                options: [.withSecurityScope, .withoutUI, .withoutMounting],
                relativeTo: nil, bookmarkDataIsStale: &stale)
            guard url.startAccessingSecurityScopedResource() else { return nil }
            defer { url.stopAccessingSecurityScopedResource() }
            guard allowed(url) else { return nil }
            let fh = try FileHandle(forReadingFrom: url)
            defer { try? fh.close() }
            if stale { try? persist(url) }
            let limit = 5_000_000
            guard let data = try fh.read(upToCount: limit), data.count < limit,
                  let report = try? pinlandReport(data), report.count < 65536 else { return strdup("") }
            return strdup(String(decoding: report, as: UTF8.self))
        } catch {
            return nil
        }
    }
}
