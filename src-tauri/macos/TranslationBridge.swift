import Foundation
import Translation

private struct Result: Encodable {
    var status: String
    var translations: [String: String] = [:]
}

// Swift keeps ownership of the task if the blocking Rust worker times out.
private final class Reply: @unchecked Sendable {
    let done = DispatchSemaphore(value: 0)
    var result = Result(status: "failed")

    @available(macOS 26.0, *)
    func run(_ texts: [String]) -> Result {
        let task = Task.detached(priority: .utility) {
            self.result = await translate(texts)
            self.done.signal()
        }
        guard done.wait(timeout: .now() + 30) == .success else {
            task.cancel()
            return Result(status: "timeout")
        }
        return result
    }
}

@available(macOS 26.0, *)
private func translate(_ texts: [String]) async -> Result {
    let source = Locale.Language(identifier: "en-US")
    let target = Locale.Language(identifier: "zh-Hans")
    let availability: LanguageAvailability
    #if compiler(>=6.3)
    if #available(macOS 26.4, *) {
        availability = LanguageAvailability(preferredStrategy: .lowLatency)
    } else {
        availability = LanguageAvailability()
    }
    #else
    availability = LanguageAvailability()
    #endif
    switch await availability.status(from: source, to: target) {
    case .supported: return Result(status: "missingLanguages")
    case .unsupported: return Result(status: "unsupported")
    case .installed: break
    @unknown default: return Result(status: "failed")
    }
    let session: TranslationSession
    #if compiler(>=6.3)
    if #available(macOS 26.4, *) {
        session = TranslationSession(installedSource: source, target: target, preferredStrategy: .lowLatency)
    } else {
        session = TranslationSession(installedSource: source, target: target)
    }
    #else
    session = TranslationSession(installedSource: source, target: target)
    #endif
    var output = Result(status: "ready")
    for text in texts {
        if Task.isCancelled { break }
        do {
            let value = try await session.translate(text).targetText
                .trimmingCharacters(in: .whitespacesAndNewlines)
            guard !value.isEmpty else {
                output.status = "partial"
                continue
            }
            output.translations[text] = value
        } catch TranslationError.notInstalled {
            return Result(status: "missingLanguages", translations: output.translations)
        } catch {
            output.status = "partial"
        }
    }
    return output
}

// Called on a background thread only. The caller releases the strdup buffer.
@_cdecl("duet_translate_skills")
public func translateSkills(_ input: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>? {
    guard #available(macOS 26.0, *) else { return strdup(#"{"status":"unsupported"}"#) }
    guard let texts = try? JSONDecoder().decode([String].self, from: Data(String(cString: input).utf8)),
          let output = try? JSONEncoder().encode(Reply().run(texts)) else { return nil }
    return strdup(String(decoding: output, as: UTF8.self))
}
