import Foundation
import AVFoundation
import MediaPlayer
import UIKit

struct NativeTrackItem {
    let id: Int64?
    let globalIndex: Int
    let title: String
    let artist: String
    let durationMs: Double
    let coverUrl: String
    let iosMediaUrl: String
    let fallbackStreamUrl: String
    let sourceUrl: String
    var isLiked: Bool
    var loudnessGain: Double

    var uniqueKey: String {
        if let id = id, id > 0 {
            return "id:\(id)"
        }
        if !sourceUrl.isEmpty {
            return "ext:\(sourceUrl)"
        }
        return "url:\(fallbackStreamUrl)"
    }

    init?(dict: [String: Any]) {
        let rawTitle = (dict["title"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        self.title = rawTitle.isEmpty ? "AmorikFM" : rawTitle
        self.artist = (dict["artist"] as? String) ?? ""
        if let numId = (dict["id"] as? NSNumber)?.int64Value, numId > 0 {
            self.id = numId
        } else {
            self.id = nil
        }
        self.globalIndex = (dict["g_idx"] as? NSNumber)?.intValue ?? -1
        self.durationMs = (dict["duration_ms"] as? NSNumber)?.doubleValue ?? 0
        self.coverUrl = (dict["cover_url"] as? String) ?? ""
        self.iosMediaUrl = (dict["ios_media_url"] as? String) ?? ""
        self.fallbackStreamUrl = (dict["stream_url"] as? String) ?? ""
        self.sourceUrl = (dict["source_url"] as? String) ?? ""
        self.isLiked = (dict["is_liked"] as? Bool) ?? false
        let rawGain = (dict["loudness_gain"] as? NSNumber)?.doubleValue ?? 1.0
        self.loudnessGain = (rawGain.isFinite && rawGain > 0.05) ? rawGain : 1.0
    }
}

final class PlaybackController {
    static let stateDefaultsKey = "amorik_player_state"

    var commandHandler: ((String, Int64) -> Void)?
    var playerEventHandler: (([String: Any]) -> Void)?
    var baseUrl: String = ""

    private let player = AVPlayer()
    private let session: URLSession

    private var queue: [NativeTrackItem] = []
    private var cursor: Int = -1
    private var repeatMode: String = "off" // "off" | "all" | "one"
    private var wantPlaying: Bool = false
    private var isBuffering: Bool = false
    private var playbackGeneration: UInt64 = 0
    private var retryCount: Int = 0
    private var isReplacingItem: Bool = false

    private var curPlaying = false
    private var curTitle = "AmorikFM"
    private var curArtist = ""
    private var curDurationMs: Double = 0
    private var curPositionMs: Double = 0
    private var curCoverUrl = ""
    private var cachedCoverUrl = ""
    private var cachedArtwork: MPMediaItemArtwork?
    private var commandsConfigured = false

    private var listenStartDate: Date?
    private var accumulatedListenMs: Double = 0
    private var listenTrackId: Int64?
    private var lastPlayedReportKey: String = ""
    private var lastPauseEmitMs: Double = 0

    private var itemStatusObs: NSKeyValueObservation?
    private var itemDurationObs: NSKeyValueObservation?
    private var playerTimeControlObs: NSKeyValueObservation?
    private var endObserver: NSObjectProtocol?
    private var failedEndObserver: NSObjectProtocol?
    private var periodicTimeObserver: Any?

    private var resolveTask: URLSessionDataTask?
    private var preloadTask: URLSessionDataTask?
    private var prepareNextTask: URLSessionDataTask?
    private var coverTask: URLSessionDataTask?

    private var preloadedKey: String = ""
    private var preloadedItem: AVPlayerItem?
    private var preloadingInFlightKey: String = ""
    private var loudnessNormEnabled: Bool = true
    private var fallbackRecs: [NativeTrackItem] = []
    private var sourcePlaylistId: Int64?
    private var fetchingRecs: Bool = false

    init() {
        let cfg = URLSessionConfiguration.default
        cfg.timeoutIntervalForRequest = 35
        cfg.timeoutIntervalForResource = 60
        self.session = URLSession(configuration: cfg)

        player.automaticallyWaitsToMinimizeStalling = true
        player.actionAtItemEnd = .none

        configureAudioSession()
        observeAudioSessionNotifications()
        setupRemoteCommands()
        observePlayerState()
    }

    deinit {
        if let obs = periodicTimeObserver {
            player.removeTimeObserver(obs)
        }
        detachCurrentItemObservers()
        NotificationCenter.default.removeObserver(self)
        cancelPendingNetworkTasks()
    }

    static func savedPlaybackStateJson() -> String {
        UserDefaults.standard.string(forKey: stateDefaultsKey) ?? ""
    }

    private func cancelPendingNetworkTasks() {
        resolveTask?.cancel()
        resolveTask = nil
        preloadTask?.cancel()
        preloadTask = nil
        prepareNextTask?.cancel()
        prepareNextTask = nil
        coverTask?.cancel()
        coverTask = nil
    }

    func configureAudioSession() {
        let audioSession = AVAudioSession.sharedInstance()
        do {
            try audioSession.setCategory(.playback, mode: .default)
            try audioSession.setActive(true)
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
            guard let self = self,
                  let info = note.userInfo,
                  let typeVal = info[AVAudioSessionInterruptionTypeKey] as? UInt,
                  let type = AVAudioSession.InterruptionType(rawValue: typeVal) else { return }
            switch type {
            case .began:
                self.flushListenTick(sendToServer: true)
                self.player.pause()
                self.curPlaying = false
                self.publishNowPlayingInfo()
                self.emitStateEvent("pause")
            case .ended:
                if let optVal = info[AVAudioSessionInterruptionOptionKey] as? UInt {
                    let opts = AVAudioSession.InterruptionOptions(rawValue: optVal)
                    if opts.contains(.shouldResume) && self.wantPlaying {
                        self.configureAudioSession()
                        self.player.play()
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
            guard let self = self,
                  let info = note.userInfo,
                  let reasonVal = info[AVAudioSessionRouteChangeReasonKey] as? UInt,
                  let reason = AVAudioSession.RouteChangeReason(rawValue: reasonVal) else { return }
            if reason == .oldDeviceUnavailable {
                self.pausePlayback()
            }
        }
    }

    private func observePlayerState() {
        playerTimeControlObs = player.observe(\.timeControlStatus, options: [.new]) { [weak self] avp, _ in
            DispatchQueue.main.async {
                guard let self = self else { return }
                self.handleTimeControlChange(avp.timeControlStatus)
            }
        }

        let interval = CMTime(seconds: 0.15, preferredTimescale: 600)
        periodicTimeObserver = player.addPeriodicTimeObserver(forInterval: interval, queue: .main) { [weak self] time in
            guard let self = self else { return }
            let sec = CMTimeGetSeconds(time)
            guard sec.isFinite && sec >= 0 else { return }
            self.curPositionMs = sec * 1000.0
            if let item = self.player.currentItem {
                let dur = CMTimeGetSeconds(item.duration)
                if dur.isFinite && dur > 0 {
                    self.curDurationMs = dur * 1000.0
                }
            }
            if self.curPlaying {
                self.tickListenAccumulator()
            }
            self.emitStateEvent("timeupdate")
        }
    }

    private func handleTimeControlChange(_ status: AVPlayer.TimeControlStatus) {
        if isReplacingItem { return }
        switch status {
        case .playing:
            isBuffering = false
            curPlaying = true
            startListenTickIfNeeded()
            if let item = player.currentItem {
                let dur = CMTimeGetSeconds(item.duration)
                if dur.isFinite && dur > 0 {
                    curDurationMs = dur * 1000.0
                }
            }
            let sec = CMTimeGetSeconds(player.currentTime())
            if sec.isFinite && sec >= 0 {
                curPositionMs = sec * 1000.0
            }
            reportTrackPlayOnceIfNeeded()
            publishNowPlayingInfo()
            emitStateEvent("playing")
            schedulePreloadNextTracks()
        case .waitingToPlayAtSpecifiedRate:
            stopListenTick()
            isBuffering = wantPlaying
            curPlaying = false
            publishNowPlayingInfo()
            emitStateEvent("waiting")
        case .paused:
            flushListenTick(sendToServer: true)
            isBuffering = false
            curPlaying = false
            if !wantPlaying {
                let sec = CMTimeGetSeconds(player.currentTime())
                if sec.isFinite && sec >= 0 {
                    curPositionMs = sec * 1000.0
                }
                publishNowPlayingInfo()
                emitStateEvent("pause")
            }
        @unknown default:
            break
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
            guard let self = self else { return .commandFailed }
            DispatchQueue.main.async { self.resumePlayback() }
            return .success
        }

        center.pauseCommand.isEnabled = true
        center.pauseCommand.addTarget { [weak self] _ in
            guard let self = self else { return .commandFailed }
            DispatchQueue.main.async { self.pausePlayback() }
            return .success
        }

        center.togglePlayPauseCommand.isEnabled = true
        center.togglePlayPauseCommand.addTarget { [weak self] _ in
            guard let self = self else { return .commandFailed }
            DispatchQueue.main.async { self.togglePlayback() }
            return .success
        }

        center.nextTrackCommand.isEnabled = true
        center.nextTrackCommand.addTarget { [weak self] _ in
            guard let self = self else { return .commandFailed }
            DispatchQueue.main.async { self.nextTrack(manual: true) }
            return .success
        }

        center.previousTrackCommand.isEnabled = true
        center.previousTrackCommand.addTarget { [weak self] _ in
            guard let self = self else { return .commandFailed }
            DispatchQueue.main.async { self.prevTrack() }
            return .success
        }

        center.changePlaybackPositionCommand.isEnabled = true
        center.changePlaybackPositionCommand.addTarget { [weak self] event in
            guard let self = self,
                  let posEvent = event as? MPChangePlaybackPositionCommandEvent else {
                return .commandFailed
            }
            DispatchQueue.main.async { self.seekTo(seconds: posEvent.positionTime) }
            return .success
        }

        center.likeCommand.isEnabled = true
        center.likeCommand.addTarget { [weak self] _ in
            self?.commandHandler?("toggle_like", 0)
            return .success
        }
    }

    // MARK: - Native Queue & Playback Control

    func playFromJsonPayload(_ jsonString: String) {
        DispatchQueue.main.async {
            guard let data = jsonString.data(using: .utf8),
                  let obj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { return }
            self.applyQueuePayload(obj)
            let forceRecover = (obj["force_recover"] as? Bool) ?? false
            self.startTrackAtCurrentCursor(forceRecover: forceRecover)
        }
    }

    func syncQueueFromJsonPayload(_ jsonString: String) {
        DispatchQueue.main.async {
            guard let data = jsonString.data(using: .utf8),
                  let obj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { return }
            self.applyQueuePayload(obj)
            if let cur = self.currentTrackItem() {
                self.updateMetadataFromTrack(cur, resetTime: false)
            }
            self.schedulePreloadNextTracks()
        }
    }

    func handleNativeCommand(_ cmd: String, arg: Double) {
        DispatchQueue.main.async {
            switch cmd {
            case "play":
                self.resumePlayback()
            case "pause":
                self.pausePlayback()
            case "toggle":
                self.togglePlayback()
            case "next":
                self.nextTrack(manual: true)
            case "prev":
                self.prevTrack()
            case "seek":
                self.seekTo(seconds: arg / 1000.0)
            case "stop":
                self.stopPlaybackOnly()
            case "emitState":
                self.emitStateEvent("sync")
            case "setLoudnessNorm":
                self.loudnessNormEnabled = arg > 0.5
                self.applyCurrentVolume()
            default:
                break
            }
        }
    }

    private func applyQueuePayload(_ obj: [String: Any]) {
        if (obj["clear_preload"] as? Bool) == true {
            preloadedKey = ""
            preloadedItem = nil
            preloadingInFlightKey = ""
            preloadTask?.cancel()
            preloadTask = nil
        }
        if let rep = obj["repeat"] as? String {
            repeatMode = rep
        }
        if let norm = obj["loudness_norm"] as? Bool {
            loudnessNormEnabled = norm
        }
        if let pid = (obj["playlist_id"] as? NSNumber)?.int64Value, pid > 0 {
            sourcePlaylistId = pid
        } else if obj.keys.contains("playlist_id") && obj["playlist_id"] is NSNull {
            sourcePlaylistId = nil
        }
        if let recsRaw = obj["fallback_recs"] as? [[String: Any]] {
            fallbackRecs = recsRaw.compactMap { NativeTrackItem(dict: $0) }
        }
        if let rawItems = obj["tracks"] as? [[String: Any]] {
            var parsed: [NativeTrackItem] = []
            parsed.reserveCapacity(rawItems.count)
            for d in rawItems {
                if let item = NativeTrackItem(dict: d) {
                    parsed.append(item)
                }
            }
            queue = parsed
        }
        if let c = (obj["cursor"] as? NSNumber)?.intValue {
            if !queue.isEmpty {
                cursor = max(0, min(queue.count - 1, c))
            } else {
                cursor = -1
            }
        }
        applyCurrentVolume()
    }

    private func applyCurrentVolume() {
        guard loudnessNormEnabled else {
            player.volume = 1.0
            return
        }
        let g = currentTrackItem()?.loudnessGain ?? 1.0
        // Leave slight headroom so boosted tracks and attenuated tracks perceive evenly
        let vol = Float(min(1.0, max(0.18, 0.80 * g)))
        player.volume = vol
    }

    private func currentTrackItem() -> NativeTrackItem? {
        guard cursor >= 0, cursor < queue.count else { return nil }
        return queue[cursor]
    }

    func resumePlayback() {
        configureAudioSession()
        wantPlaying = true
        if player.currentItem == nil {
            if currentTrackItem() != nil {
                startTrackAtCurrentCursor(forceRecover: false)
            }
            return
        }
        player.play()
        publishNowPlayingInfo()
        emitStateEvent("playing")
    }

    func pausePlayback() {
        wantPlaying = false
        curPlaying = false
        isBuffering = false
        flushListenTick(sendToServer: true)
        player.pause()
        let sec = CMTimeGetSeconds(player.currentTime())
        if sec.isFinite && sec >= 0 {
            curPositionMs = sec * 1000.0
        }
        publishNowPlayingInfo()
        emitStateEvent("pause")
    }

    func togglePlayback() {
        if curPlaying || (wantPlaying && isBuffering) {
            pausePlayback()
        } else {
            resumePlayback()
        }
    }

    func stopPlaybackOnly() {
        wantPlaying = false
        curPlaying = false
        isBuffering = false
        playbackGeneration &+= 1
        resolveTask?.cancel()
        resolveTask = nil
        flushListenTick(sendToServer: true)
        player.pause()
        publishNowPlayingInfo()
        emitStateEvent("pause")
    }

    func seekTo(seconds: Double) {
        let safeSec = max(0.0, seconds.isFinite ? seconds : 0.0)
        curPositionMs = safeSec * 1000.0
        let cm = CMTime(seconds: safeSec, preferredTimescale: 600)
        player.seek(to: cm, toleranceBefore: .zero, toleranceAfter: .zero) { [weak self] _ in
            DispatchQueue.main.async {
                guard let self = self else { return }
                self.publishNowPlayingInfo()
                self.emitStateEvent("seeked")
            }
        }
        publishNowPlayingInfo()
        emitStateEvent("seeked")
    }

    func nextTrack(manual: Bool) {
        guard !queue.isEmpty else { return }
        if cursor + 1 < queue.count {
            cursor += 1
            startTrackAtCurrentCursor(forceRecover: false)
        } else if repeatMode == "all" {
            cursor = 0
            startTrackAtCurrentCursor(forceRecover: false)
        } else if !fallbackRecs.isEmpty {
            let addItems = Array(fallbackRecs.prefix(12))
            fallbackRecs.removeFirst(addItems.count)
            queue.append(contentsOf: addItems)
            cursor += 1
            emitQueueAppended(addItems)
            startTrackAtCurrentCursor(forceRecover: false)
        } else if sourcePlaylistId != nil && !fetchingRecs {
            fetchPlaylistRecommendationsAndContinue(manual: manual)
        } else if manual {
            cursor = 0
            startTrackAtCurrentCursor(forceRecover: false)
        } else {
            wantPlaying = false
            curPlaying = false
            isBuffering = false
            flushListenTick(sendToServer: true)
            player.pause()
            seekTo(seconds: 0)
            publishNowPlayingInfo()
            emitStateEvent("ended")
        }
    }

    private func emitQueueAppended(_ added: [NativeTrackItem]) {
        let arr: [[String: Any]] = added.map { tr in
            var d: [String: Any] = [
                "title": tr.title,
                "artist": tr.artist,
                "duration_ms": tr.durationMs,
                "cover_url": tr.coverUrl,
                "ios_media_url": tr.iosMediaUrl,
                "stream_url": tr.fallbackStreamUrl,
                "source_url": tr.sourceUrl,
                "is_liked": tr.isLiked,
                "loudness_gain": tr.loudnessGain
            ]
            if let id = tr.id { d["id"] = id }
            return d
        }
        playerEventHandler?([
            "type": "queue_appended",
            "tracks": arr,
            "cursor": cursor
        ])
    }

    private func fetchPlaylistRecommendationsAndContinue(manual: Bool) {
        guard let plId = sourcePlaylistId else { return }
        fetchingRecs = true
        let absUrl = buildAbsoluteUrl("/api/playlists/\(plId)/recommendations?offset=\(queue.count)&limit=10", appendRecover: false)
        guard let u = URL(string: absUrl) else {
            fetchingRecs = false
            return
        }
        session.dataTask(with: u) { [weak self] data, _, _ in
            DispatchQueue.main.async {
                guard let self = self else { return }
                self.fetchingRecs = false
                var added: [NativeTrackItem] = []
                if let data = data,
                   let obj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
                   let items = obj["items"] as? [[String: Any]] {
                    let cs = CharacterSet.urlQueryAllowed
                    for raw in items {
                        guard let srcUrl = raw["source_url"] as? String, !srcUrl.isEmpty else { continue }
                        let title = (raw["title"] as? String) ?? "Трек"
                        let artist = (raw["artist"] as? String) ?? ""
                        let eu = srcUrl.addingPercentEncoding(withAllowedCharacters: cs) ?? ""
                        let et = title.addingPercentEncoding(withAllowedCharacters: cs) ?? ""
                        let ea = artist.addingPercentEncoding(withAllowedCharacters: cs) ?? ""
                        let extIos = "/api/media/ios-media-external?url=\(eu)&title=\(et)&artist=\(ea)"
                        let extStream = "/api/media/stream-external?url=\(eu)&title=\(et)&artist=\(ea)"
                        let d: [String: Any] = [
                            "title": title,
                            "artist": artist,
                            "duration_ms": (raw["duration_ms"] as? NSNumber)?.doubleValue ?? 0,
                            "cover_url": (raw["thumbnail"] as? String) ?? "",
                            "ios_media_url": extIos,
                            "stream_url": extStream,
                            "source_url": srcUrl,
                            "is_liked": false
                        ]
                        if let ni = NativeTrackItem(dict: d) {
                            added.append(ni)
                        }
                    }
                }
                if !added.isEmpty {
                    self.queue.append(contentsOf: added)
                    self.cursor += 1
                    self.emitQueueAppended(added)
                    self.startTrackAtCurrentCursor(forceRecover: false)
                } else if manual && !self.queue.isEmpty {
                    self.cursor = 0
                    self.startTrackAtCurrentCursor(forceRecover: false)
                } else {
                    self.wantPlaying = false
                    self.curPlaying = false
                    self.isBuffering = false
                    self.player.pause()
                    self.seekTo(seconds: 0)
                    self.publishNowPlayingInfo()
                    self.emitStateEvent("ended")
                }
            }
        }.resume()
    }

    func prevTrack() {
        let curSec = CMTimeGetSeconds(player.currentTime())
        if curSec.isFinite && curSec > 3.0 {
            seekTo(seconds: 0)
            return
        }
        guard !queue.isEmpty else { return }
        if cursor > 0 {
            cursor -= 1
            startTrackAtCurrentCursor(forceRecover: false)
        } else if repeatMode == "all" {
            cursor = queue.count - 1
            startTrackAtCurrentCursor(forceRecover: false)
        } else {
            seekTo(seconds: 0)
        }
    }

    private func startTrackAtCurrentCursor(forceRecover: Bool) {
        guard let tr = currentTrackItem() else { return }
        flushListenTick(sendToServer: true)
        listenTrackId = tr.id
        accumulatedListenMs = 0
        listenStartDate = nil
        lastPlayedReportKey = ""

        playbackGeneration &+= 1
        let gen = playbackGeneration
        if !forceRecover {
            retryCount = 0
        }
        wantPlaying = true
        curPlaying = false
        isBuffering = true

        resolveTask?.cancel()
        resolveTask = nil
        preloadTask?.cancel()
        preloadTask = nil

        detachCurrentItemObservers()
        isReplacingItem = true
        player.pause()
        player.replaceCurrentItem(with: nil)
        isReplacingItem = false

        configureAudioSession()
        updateMetadataFromTrack(tr, resetTime: true)
        applyCurrentVolume()
        emitStateEvent("trackchange")

        if !forceRecover, preloadedKey == tr.uniqueKey, let cachedItem = preloadedItem {
            preloadedKey = ""
            preloadedItem = nil
            attachAndPlayItem(cachedItem, for: tr, generation: gen)
            return
        }

        let relPath = tr.iosMediaUrl.isEmpty ? tr.fallbackStreamUrl : tr.iosMediaUrl
        let resolvedEndpoint = buildAbsoluteUrl(relPath, appendRecover: forceRecover)
        guard let reqUrl = URL(string: resolvedEndpoint) else {
            handleLoadFailure(message: "Некорректная ссылка трека", track: tr, generation: gen)
            return
        }

        if tr.iosMediaUrl.isEmpty {
            let item = makePlayerItem(url: reqUrl)
            attachAndPlayItem(item, for: tr, generation: gen)
            return
        }

        var req = URLRequest(url: reqUrl)
        req.cachePolicy = .reloadIgnoringLocalCacheData
        let task = session.dataTask(with: req) { [weak self] data, resp, err in
            DispatchQueue.main.async {
                guard let self = self, self.playbackGeneration == gen else { return }
                if let err = err as NSError?, err.code == NSURLErrorCancelled {
                    return
                }
                if let http = resp as? HTTPURLResponse, http.statusCode >= 400 {
                    if self.retryCount < 1 && !forceRecover {
                        self.retryCount += 1
                        self.startTrackAtCurrentCursor(forceRecover: true)
                        return
                    }
                    let fallbackAbs = self.buildAbsoluteUrl(tr.fallbackStreamUrl, appendRecover: forceRecover)
                    if let fbUrl = URL(string: fallbackAbs), !tr.fallbackStreamUrl.isEmpty {
                        self.attachAndPlayItem(self.makePlayerItem(url: fbUrl), for: tr, generation: gen)
                        return
                    }
                    self.handleLoadFailure(message: "Источник недоступен (HTTP \(http.statusCode))", track: tr, generation: gen)
                    return
                }
                guard let data = data,
                      let obj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
                      let urlStr = obj["url"] as? String, !urlStr.isEmpty else {
                    let fallbackAbs = self.buildAbsoluteUrl(tr.fallbackStreamUrl, appendRecover: forceRecover)
                    if let fbUrl = URL(string: fallbackAbs) {
                        self.attachAndPlayItem(self.makePlayerItem(url: fbUrl), for: tr, generation: gen)
                    } else {
                        self.handleLoadFailure(message: "Не удалось получить поток трека", track: tr, generation: gen)
                    }
                    return
                }
                if let dur = (obj["duration_ms"] as? NSNumber)?.doubleValue, dur > 0, self.curDurationMs <= 0 {
                    self.curDurationMs = dur
                }
                if let lg = (obj["loudness_gain"] as? NSNumber)?.doubleValue, lg.isFinite, lg > 0.05 {
                    if self.cursor >= 0 && self.cursor < self.queue.count && self.queue[self.cursor].uniqueKey == tr.uniqueKey {
                        self.queue[self.cursor].loudnessGain = lg
                    }
                    if self.playbackGeneration == gen {
                        self.applyCurrentVolume()
                    }
                }
                let finalUrlStr = self.buildAbsoluteUrl(urlStr, appendRecover: false)
                guard let mediaUrl = URL(string: finalUrlStr) else {
                    self.handleLoadFailure(message: "Некорректный адрес потока", track: tr, generation: gen)
                    return
                }
                self.attachAndPlayItem(self.makePlayerItem(url: mediaUrl), for: tr, generation: gen)
            }
        }
        resolveTask = task
        task.resume()
    }

    private func makePlayerItem(url: URL) -> AVPlayerItem {
        let asset = AVURLAsset(url: url)
        let item = AVPlayerItem(asset: asset, automaticallyLoadedAssetKeys: ["playable", "duration"])
        item.preferredForwardBufferDuration = 2.5
        return item
    }

    private func attachAndPlayItem(_ item: AVPlayerItem, for track: NativeTrackItem, generation: UInt64) {
        guard playbackGeneration == generation else { return }
        detachCurrentItemObservers()

        isReplacingItem = true
        player.replaceCurrentItem(with: item)
        isReplacingItem = false

        itemStatusObs = item.observe(\.status, options: [.new]) { [weak self] itm, _ in
            DispatchQueue.main.async {
                guard let self = self, self.playbackGeneration == generation else { return }
                switch itm.status {
                case .readyToPlay:
                    let dur = CMTimeGetSeconds(itm.duration)
                    if dur.isFinite && dur > 0 {
                        self.curDurationMs = dur * 1000.0
                    }
                    self.publishNowPlayingInfo()
                    self.emitStateEvent("loadedmetadata")
                case .failed:
                    let msg = itm.error?.localizedDescription ?? "Ошибка воспроизведения"
                    self.handleLoadFailure(message: msg, track: track, generation: generation)
                default:
                    break
                }
            }
        }

        itemDurationObs = item.observe(\.duration, options: [.new]) { [weak self] itm, _ in
            DispatchQueue.main.async {
                guard let self = self, self.playbackGeneration == generation else { return }
                let dur = CMTimeGetSeconds(itm.duration)
                if dur.isFinite && dur > 0 {
                    self.curDurationMs = dur * 1000.0
                    self.publishNowPlayingInfo()
                    self.emitStateEvent("loadedmetadata")
                }
            }
        }

        endObserver = NotificationCenter.default.addObserver(
            forName: .AVPlayerItemDidPlayToEndTime,
            object: item,
            queue: .main
        ) { [weak self] _ in
            guard let self = self, self.playbackGeneration == generation else { return }
            self.flushListenTick(sendToServer: true)
            if self.repeatMode == "one" {
                self.curPositionMs = 0
                self.player.seek(to: .zero) { [weak self] _ in
                    DispatchQueue.main.async {
                        self?.player.play()
                        self?.publishNowPlayingInfo()
                    }
                }
                return
            }
            self.nextTrack(manual: false)
        }

        failedEndObserver = NotificationCenter.default.addObserver(
            forName: .AVPlayerItemFailedToPlayToEndTime,
            object: item,
            queue: .main
        ) { [weak self] note in
            guard let self = self, self.playbackGeneration == generation else { return }
            let err = note.userInfo?[AVPlayerItemFailedToPlayToEndTimeErrorKey] as? NSError
            self.handleLoadFailure(message: err?.localizedDescription ?? "Обрыв потока", track: track, generation: generation)
        }

        if wantPlaying {
            player.play()
        }
        publishNowPlayingInfo()
    }

    private func detachCurrentItemObservers() {
        itemStatusObs?.invalidate()
        itemStatusObs = nil
        itemDurationObs?.invalidate()
        itemDurationObs = nil
        if let endObs = endObserver {
            NotificationCenter.default.removeObserver(endObs)
            endObserver = nil
        }
        if let failObs = failedEndObserver {
            NotificationCenter.default.removeObserver(failObs)
            failedEndObserver = nil
        }
    }

    private func handleLoadFailure(message: String, track: NativeTrackItem, generation: UInt64) {
        guard playbackGeneration == generation else { return }
        if retryCount < 2 && wantPlaying {
            retryCount += 1
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.45) { [weak self] in
                guard let self = self, self.playbackGeneration == generation, self.wantPlaying else { return }
                self.startTrackAtCurrentCursor(forceRecover: self.retryCount >= 1)
            }
            return
        }
        isBuffering = false
        curPlaying = false
        emitStateEvent("error", errorMessage: message)
        if queue.count > 1 && wantPlaying {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.7) { [weak self] in
                guard let self = self, self.playbackGeneration == generation, self.wantPlaying else { return }
                self.nextTrack(manual: false)
            }
        }
    }

    private func schedulePreloadNextTracks() {
        guard !queue.isEmpty, cursor >= 0 else { return }
        let nextIdx: Int?
        if cursor + 1 < queue.count {
            nextIdx = cursor + 1
        } else if repeatMode == "all" && queue.count > 1 {
            nextIdx = 0
        } else {
            nextIdx = nil
        }
        guard let nIdx = nextIdx, nIdx != cursor else { return }
        let nextTr = queue[nIdx]
        let key = nextTr.uniqueKey
        if preloadedKey == key || preloadingInFlightKey == key {
            return
        }
        if nextTr.iosMediaUrl.isEmpty { return }
        let resolveUrlStr = buildAbsoluteUrl(nextTr.iosMediaUrl, appendRecover: false)
        guard let url = URL(string: resolveUrlStr) else { return }

        preloadingInFlightKey = key
        preloadTask?.cancel()
        var req = URLRequest(url: url)
        req.cachePolicy = .reloadIgnoringLocalCacheData
        let task = session.dataTask(with: req) { [weak self] data, resp, _ in
            DispatchQueue.main.async {
                guard let self = self else { return }
                if self.preloadingInFlightKey == key {
                    self.preloadingInFlightKey = ""
                }
                guard let http = resp as? HTTPURLResponse, http.statusCode < 400,
                      let data = data,
                      let obj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
                      let urlStr = obj["url"] as? String, !urlStr.isEmpty else { return }
                let abs = self.buildAbsoluteUrl(urlStr, appendRecover: false)
                guard let mediaUrl = URL(string: abs) else { return }
                self.preloadedKey = key
                self.preloadedItem = self.makePlayerItem(url: mediaUrl)
            }
        }
        preloadTask = task
        task.resume()

        // Also warm track +2 metadata/HLS cache quietly on Rust server
        let n2Idx = nIdx + 1
        if n2Idx < queue.count {
            let t2 = queue[n2Idx]
            if let t2Id = t2.id, t2Id > 0 {
                let prepStr = buildAbsoluteUrl("/api/tracks/\(t2Id)/prepare", appendRecover: false)
                if let pUrl = URL(string: prepStr) {
                    var pReq = URLRequest(url: pUrl)
                    pReq.httpMethod = "POST"
                    prepareNextTask?.cancel()
                    prepareNextTask = session.dataTask(with: pReq)
                    prepareNextTask?.resume()
                }
            }
        }
    }

    // MARK: - Stats / NowPlaying / Bridge Events

    private func reportTrackPlayOnceIfNeeded() {
        guard let tr = currentTrackItem(), let id = tr.id, id > 0 else { return }
        let key = "\(cursor):\(id)"
        if lastPlayedReportKey == key { return }
        lastPlayedReportKey = key
        let urlStr = buildAbsoluteUrl("/api/tracks/\(id)/play", appendRecover: false)
        guard let url = URL(string: urlStr) else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        session.dataTask(with: req).resume()
    }

    private func startListenTickIfNeeded() {
        if listenStartDate == nil {
            listenStartDate = Date()
        }
    }

    private func stopListenTick() {
        if let start = listenStartDate {
            let dt = Date().timeIntervalSince(start) * 1000.0
            if dt > 0 && dt < 900_000 {
                accumulatedListenMs += dt
            }
            listenStartDate = nil
        }
    }

    private func tickListenAccumulator() {
        let now = Date()
        if let start = listenStartDate {
            let dt = now.timeIntervalSince(start) * 1000.0
            if dt > 0 && dt < 900_000 {
                accumulatedListenMs += dt
            }
        }
        listenStartDate = now
        if accumulatedListenMs >= 10000 {
            flushListenTick(sendToServer: true)
        }
    }

    private func flushListenTick(sendToServer: Bool) {
        stopListenTick()
        let ms = Int64(accumulatedListenMs.rounded())
        guard sendToServer, let tid = listenTrackId, tid > 0, ms >= 500 else {
            if ms >= 500 { accumulatedListenMs = 0 }
            return
        }
        accumulatedListenMs = 0
        let urlStr = buildAbsoluteUrl("/api/tracks/\(tid)/listen", appendRecover: false)
        guard let url = URL(string: urlStr) else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: ["ms": ms])
        session.dataTask(with: req).resume()
    }

    private func emitStateEvent(_ type: String, errorMessage: String? = nil) {
        let nowMs = CFAbsoluteTimeGetCurrent() * 1000.0
        if type == "pause" && nowMs - lastPauseEmitMs < 50 { return }
        if type == "pause" { lastPauseEmitMs = nowMs }

        let tr = currentTrackItem()
        var payload: [String: Any] = [
            "type": type,
            "cursor": cursor,
            "playing": curPlaying,
            "want_playing": wantPlaying,
            "buffering": isBuffering,
            "repeat": repeatMode,
            "current_time": max(0.0, curPositionMs / 1000.0),
            "duration": max(0.0, curDurationMs / 1000.0),
            "track_key": tr?.uniqueKey ?? "",
            "source_url": tr?.sourceUrl ?? ""
        ]
        if let id = tr?.id {
            payload["track_id"] = id
        }
        if let gIdx = tr?.globalIndex, gIdx >= 0 {
            payload["global_cursor"] = gIdx
        }
        if let err = errorMessage {
            payload["error"] = err
        }
        playerEventHandler?(payload)
    }

    private func updateMetadataFromTrack(_ tr: NativeTrackItem, resetTime: Bool) {
        curTitle = tr.title
        curArtist = tr.artist
        if resetTime {
            curPositionMs = 0
            curDurationMs = tr.durationMs > 0 ? tr.durationMs : 0
        }
        let resolvedCover = tr.coverUrl.isEmpty ? "" : buildAbsoluteUrl(tr.coverUrl, appendRecover: false)
        curCoverUrl = resolvedCover
        DispatchQueue.main.async {
            MPRemoteCommandCenter.shared().likeCommand.isActive = tr.isLiked
        }
        publishNowPlayingInfo()

        if resolvedCover.isEmpty {
            cachedCoverUrl = ""
            cachedArtwork = nil
            coverTask?.cancel()
        } else if resolvedCover != cachedCoverUrl, let url = URL(string: resolvedCover) {
            coverTask?.cancel()
            let targetUrl = resolvedCover
            coverTask = session.dataTask(with: url) { [weak self] imgData, _, _ in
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

    private func buildAbsoluteUrl(_ raw: String, appendRecover: Bool) -> String {
        var out: String
        if raw.hasPrefix("http://") || raw.hasPrefix("https://") {
            out = raw
        } else if raw.isEmpty || baseUrl.isEmpty {
            out = raw
        } else if raw.hasPrefix("/") {
            out = "\(baseUrl)\(raw)"
        } else {
            out = "\(baseUrl)/\(raw)"
        }
        if appendRecover && !out.isEmpty && !out.contains("recover=") {
            let sep = out.contains("?") ? "&" : "?"
            out += "\(sep)recover=true"
        }
        return out
    }

    func updateFromJson(_ jsonString: String) {
        UserDefaults.standard.set(jsonString, forKey: Self.stateDefaultsKey)
        guard queue.isEmpty else { return }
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
        let bUrl = (obj["base_url"] as? String) ?? ""
        if baseUrl.isEmpty && !bUrl.isEmpty { baseUrl = bUrl }
        let resolvedCover = rawCover.isEmpty ? "" : buildAbsoluteUrl(rawCover, appendRecover: false)
        curCoverUrl = resolvedCover

        DispatchQueue.main.async {
            MPRemoteCommandCenter.shared().likeCommand.isActive = isLiked
        }
        publishNowPlayingInfo()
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
            center.playbackState = self.curPlaying ? .playing : (self.isBuffering ? .playing : .paused)
        }
    }

    func stopAndClear() {
        wantPlaying = false
        curPlaying = false
        isBuffering = false
        playbackGeneration &+= 1
        flushListenTick(sendToServer: true)
        cancelPendingNetworkTasks()
        detachCurrentItemObservers()
        player.pause()
        player.replaceCurrentItem(with: nil)
        preloadedKey = ""
        preloadedItem = nil
        let center = MPNowPlayingInfoCenter.default()
        center.nowPlayingInfo = nil
        center.playbackState = .stopped
        try? AVAudioSession.sharedInstance().setActive(false, options: [.notifyOthersOnDeactivation])
    }
}
