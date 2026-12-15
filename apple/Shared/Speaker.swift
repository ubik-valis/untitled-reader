import AVFoundation

/// Read aloud: speaks one sentence at a time with a system voice (on the device; nothing is
/// sent anywhere) and says when it is done, so the page can highlight and send the next.
@MainActor
final class Speaker: NSObject, AVSpeechSynthesizerDelegate {
    private let synth = AVSpeechSynthesizer()
    private var current: (utterance: AVSpeechUtterance, id: String)?
    /// Called with the sentence's id when it was spoken to the end (not when stopped).
    var finished: ((String) -> Void)?

    override init() {
        super.init()
        synth.delegate = self
    }

    /// `rate` 1 is the voice's usual speed; `language` is the book's (BCP 47), empty for the system's.
    func speak(_ text: String, id: String, language: String, rate: Double) {
        stop()
        #if os(iOS)
        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .spokenAudio, options: [.duckOthers])
        try? AVAudioSession.sharedInstance().setActive(true)
        #endif
        let u = AVSpeechUtterance(string: text)
        if !language.isEmpty, let voice = AVSpeechSynthesisVoice(language: language) ?? AVSpeechSynthesisVoice(language: String(language.prefix(2))) {
            u.voice = voice
        }
        let r = Float(rate) * AVSpeechUtteranceDefaultSpeechRate
        u.rate = min(AVSpeechUtteranceMaximumSpeechRate, max(AVSpeechUtteranceMinimumSpeechRate, r))
        u.postUtteranceDelay = 0.05
        current = (u, id)
        synth.speak(u)
    }

    func stop() {
        current = nil
        if synth.isSpeaking { synth.stopSpeaking(at: .immediate) }
    }

    nonisolated func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) {
        let done = ObjectIdentifier(utterance)
        Task { @MainActor in
            guard let c = self.current, ObjectIdentifier(c.utterance) == done else { return }
            self.current = nil
            self.finished?(c.id)
        }
    }
}
