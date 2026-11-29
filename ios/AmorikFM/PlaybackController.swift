import Foundation
import AVFoundation
import MediaPlayer
import UIKit

final class PlaybackController {
    static let stateDefaultsKey = "amorik_player_state"

    var commandHandler: ((String, Int64) -> Void)?

    private var curPlaying = false
    private var curTitle = "AmorikFM"
    private var curArtist = ""
    private var curDurationMs: Double = 0
    private var curPositionMs: Double = 0
    private var curCoverUrl = ""
    private var cachedCoverUrl = ""
    private var cachedArtwork: MPMediaItemArtwork?
    private var commandsConfigured = false
    private var coverTask: URLSessionDataTask?

    init() {
        configureAudioSession()
        observeAudioSessionNotifications()
        setupRemoteCommands()
    }

    deinit {
        NotificationCenter.default.removeObserver(self)
        coverTask?.cancel()
    }

    static func savedPlaybackStateJson() -> String {
        UserDefaults.standard.string(forKey: stateDefaultsKey) ?? ""
    }

    func configureAudioSession() {
        let session = AVAudioSession.sharedInstance()
        do {
            try session.setCategory(.playback, mode: .default)
            try session.setActive(true)
        } catch {
            NSLog("AmorikFM audio session error: %@", error.localizedDescription)
        }
    }

    private func observeAudioSessionNotifications() {
        NotificationCenter.default.addObserver(
            forName: AVAudioSession.interruptionNotification,
            object: nil,
            queue: .main
        ) { [weak self] note in
            guard let info = note.userInfo,
                  let typeVal = info[AVAudioSessionInterruptionTypeKey] as? UInt,
                  let type = AVAudioSession.InterruptionType(rawValue: typeVal) else { return }
            switch type {
            case .began:
                self?.commandHandler?("pause", 0)
            case .ended:
                if let optVal = info[AVAudioSessionInterruptionOptionKey] as? UInt {
                    let opts = AVAudioSession.InterruptionOptions(rawValue: optVal)
                    if opts.contains(.shouldResume) {
                        self?.configureAudioSession()
                        self?.commandHandler?("play", 0)
                    }
                }
            @unknown default:
                break
            }
        }

        NotificationCenter.default.addObserver(
            forName: AVAudioSession.routeChangeNotification,
            object: nil,
            queue: .main
        ) { [weak self] note in
            guard let info = note.userInfo,
                  let reasonVal = info[AVAudioSessionRouteChangeReasonKey] as? UInt,
                  let reason = AVAudioSession.RouteChangeReason(rawValue: reasonVal) else { return }
            if reason == .oldDeviceUnavailable {
                self?.commandHandler?("pause", 0)
            }
        }
    }

    private func setupRemoteCommands() {
        guard !commandsConfigured else { return }
        commandsConfigured = true

        DispatchQueue.main.async {
            UIApplication.shared.beginReceivingRemoteControlEvents()
        }

        let center = MPRemoteCommandCenter.shared()
        center.playCommand.isEnabled = true
        center.playCommand.addTarget { [weak self] _ in
            self?.configureAudioSession()
            self?.commandHandler?("play", 0)
            return .success
        }

        center.pauseCommand.isEnabled = true
        center.pauseCommand.addTarget { [weak self] _ in
            self?.commandHandler?("pause", 0)
            return .success
        }

        center.togglePlayPauseCommand.isEnabled = true
        center.togglePlayPauseCommand.addTarget { [weak self] _ in
            let cmd = (self?.curPlaying == true) ? "pause" : "play"
            if cmd == "play" { self?.configureAudioSession() }
            self?.commandHandler?(cmd, 0)
            return .success
        }

        center.nextTrackCommand.isEnabled = true
        center.nextTrackCommand.addTarget { [weak self] _ in
            self?.commandHandler?("next", 0)
            return .success
        }

        center.previousTrackCommand.isEnabled = true
        center.previousTrackCommand.addTarget { [weak self] _ in
            self?.commandHandler?("prev", 0)
            return .success
        }

        center.changePlaybackPositionCommand.isEnabled = true
        center.changePlaybackPositionCommand.addTarget { [weak self] event in
            guard let posEvent = event as? MPChangePlaybackPositionCommandEvent else {
                return .commandFailed
            }
            self?.commandHandler?("seek", Int64(posEvent.positionTime * 1000.0))
            return .success
        }

        center.likeCommand.isEnabled = true
        center.likeCommand.addTarget { [weak self] _ in
            self?.commandHandler?("toggle_like", 0)
            return .success
        }
    }

    func updateFromJson(_ jsonString: String) {
        UserDefaults.standard.set(jsonString, forKey: Self.stateDefaultsKey)
        guard let data = jsonString.data(using: .utf8),
              let obj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
            return
        }

        curTitle = (obj["title"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? "AmorikFM"
        if curTitle.isEmpty { curTitle = "AmorikFM" }
        curArtist = (obj["artist"] as? String) ?? ""
        curPlaying = (obj["is_playing"] as? Bool) ?? false
        let isLiked = (obj["is_liked"] as? Bool) ?? false
        curPositionMs = Double((obj["position_ms"] as? NSNumber)?.int64Value ?? 0)
        curDurationMs = Double((obj["duration_ms"] as? NSNumber)?.int64Value ?? 0)

        let rawCover = (obj["cover_url"] as? String) ?? ""
        let baseUrl = (obj["base_url"] as? String) ?? ""
        let resolvedCover: String
        if rawCover.hasPrefix("http://") || rawCover.hasPrefix("https://") {
            resolvedCover = rawCover
        } else if !rawCover.isEmpty && !baseUrl.isEmpty {
            resolvedCover = rawCover.hasPrefix("/") ? "\(baseUrl)\(rawCover)" : "\(baseUrl)/\(rawCover)"
        } else {
            resolvedCover = ""
        }
        curCoverUrl = resolvedCover

        if curPlaying {
            configureAudioSession()
        }

        DispatchQueue.main.async {
            MPRemoteCommandCenter.shared().likeCommand.isActive = isLiked
        }
        publishNowPlayingInfo()

        if resolvedCover.isEmpty {
            cachedCoverUrl = ""
            cachedArtwork = nil
            coverTask?.cancel()
        } else if resolvedCover != cachedCoverUrl, let url = URL(string: resolvedCover) {
            coverTask?.cancel()
            let targetUrl = resolvedCover
            coverTask = URLSession.shared.dataTask(with: url) { [weak self] imgData, _, _ in
                guard let self = self,
                      let imgData = imgData,
                      let image = UIImage(data: imgData) else { return }
                let art = MPMediaItemArtwork(boundsSize: image.size) { _ in image }
                DispatchQueue.main.async {
                    guard self.curCoverUrl == targetUrl else { return }
                    self.cachedCoverUrl = targetUrl
                    self.cachedArtwork = art
                    self.publishNowPlayingInfo()
                }
            }
            coverTask?.resume()
        }
    }

    private func publishNowPlayingInfo() {
        var info: [String: Any] = [
            MPMediaItemPropertyTitle: curTitle,
            MPMediaItemPropertyArtist: curArtist,
            MPMediaItemPropertyAlbumTitle: "AmorikFM",
            MPNowPlayingInfoPropertyMediaType: MPNowPlayingInfoMediaType.audio.rawValue,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: max(0.0, curPositionMs / 1000.0),
            MPNowPlayingInfoPropertyPlaybackRate: curPlaying ? 1.0 : 0.0
        ]
        if curDurationMs > 0 {
            info[MPMediaItemPropertyPlaybackDuration] = curDurationMs / 1000.0
        }
        if let art = cachedArtwork, cachedCoverUrl == curCoverUrl {
            info[MPMediaItemPropertyArtwork] = art
        }

        DispatchQueue.main.async {
            let center = MPNowPlayingInfoCenter.default()
            center.nowPlayingInfo = info
            center.playbackState = self.curPlaying ? .playing : .paused
        }
    }

    func stopAndClear() {
        curPlaying = false
        coverTask?.cancel()
        let center = MPNowPlayingInfoCenter.default()
        center.nowPlayingInfo = nil
        center.playbackState = .stopped
        try? AVAudioSession.sharedInstance().setActive(false, options: [.notifyOthersOnDeactivation])
    }
}
