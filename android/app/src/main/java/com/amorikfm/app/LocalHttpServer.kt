package com.amorikfm.app

import android.content.Context
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.InputStream
import java.io.OutputStream
import java.io.RandomAccessFile
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URLDecoder
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

data class BatchJobState(
    val jobId: String,
    val label: String,
    @Volatile var total: Int,
    @Volatile var completed: Int = 0,
    @Volatile var failed: Int = 0,
    @Volatile var currentTrack: String? = null,
    @Volatile var done: Boolean = false,
    val jobType: String = "cache",
    @Volatile var percent: Int = 0,
    @Volatile var statusText: String = "",
    @Volatile var playlistId: Long? = null,
    @Volatile var followUpJobId: String? = null,
    @Volatile var error: String? = null
) {
    fun toJson(): JSONObject = JSONObject()
        .put("job_id", jobId)
        .put("job_type", jobType)
        .put("label", label)
        .put("total", total)
        .put("completed", completed)
        .put("failed", failed)
        .put("percent", percent)
        .put("status_text", statusText)
        .put("current_track", currentTrack ?: JSONObject.NULL)
        .put("playlist_id", playlistId ?: JSONObject.NULL)
        .put("follow_up_job_id", followUpJobId ?: JSONObject.NULL)
        .put("error", error ?: JSONObject.NULL)
        .put("errors", JSONArray())
        .put("done", done)
}

class LocalHttpServer(
    private val context: Context,
    private val settings: SettingsStore,
    private val db: AmorikDb,
    private val media: AmorikMedia
) {
    private val pool = Executors.newCachedThreadPool()
    private val jobs = ConcurrentHashMap<String, BatchJobState>()
    private val shares = ConcurrentHashMap<String, String>()

    companion object {
        @Volatile
        var pendingDeepLink: String? = null
    }

    @Volatile
    private var serverSocket: ServerSocket? = null

    @Volatile
    var port: Int = 0
        private set

    fun start(): Int {
        if (serverSocket != null && port > 0) return port
        val ss = runCatching {
            ServerSocket(18765, 64, InetAddress.getByName("127.0.0.1"))
        }.getOrElse {
            ServerSocket(0, 64, InetAddress.getByName("127.0.0.1"))
        }
        serverSocket = ss
        port = ss.localPort
        thread(isDaemon = true, name = "amorik-http") {
            while (!ss.isClosed) {
                val sock = runCatching { ss.accept() }.getOrNull() ?: break
                pool.execute { handleSocket(sock) }
            }
        }
        return port
    }

    fun stop() {
        runCatching { serverSocket?.close() }
        serverSocket = null
    }

    private fun handleSocket(socket: Socket) {
        socket.use { s ->
            runCatching {
                val inp = s.getInputStream()
                val out = s.getOutputStream()
                val req = readHttpRequest(inp) ?: return
                dispatch(req, out)
                out.flush()
            }
        }
    }

    private data class HttpReq(
        val method: String,
        val path: String,
        val query: Map<String, String>,
        val headers: Map<String, String>,
        val body: ByteArray
    )

    private fun readHttpRequest(inp: InputStream): HttpReq? {
        val headerBuf = ByteArrayOutputStream()
        var matched = 0
        while (true) {
            val b = inp.read()
            if (b < 0) return null
            headerBuf.write(b)
            matched = when (matched) {
                0 -> if (b == '\r'.code) 1 else 0
                1 -> if (b == '\n'.code) 2 else if (b == '\r'.code) 1 else 0
                2 -> if (b == '\r'.code) 3 else 0
                3 -> if (b == '\n'.code) 4 else if (b == '\r'.code) 1 else 0
                else -> 0
            }
            if (matched == 4 || headerBuf.size() > 65536) break
        }
        val headerText = headerBuf.toString("UTF-8")
        val lines = headerText.split("\r\n")
        if (lines.isEmpty()) return null
        val reqParts = lines[0].split(" ")
        if (reqParts.size < 2) return null
        val method = reqParts[0].uppercase()
        val rawTarget = reqParts[1]
        val qIdx = rawTarget.indexOf('?')
        val path = if (qIdx >= 0) rawTarget.substring(0, qIdx) else rawTarget
        val queryStr = if (qIdx >= 0) rawTarget.substring(qIdx + 1) else ""
        val query = parseQuery(queryStr)

        val headers = mutableMapOf<String, String>()
        for (i in 1 until lines.size) {
            val ln = lines[i]
            val cIdx = ln.indexOf(':')
            if (cIdx > 0) {
                headers[ln.substring(0, cIdx).trim().lowercase()] = ln.substring(cIdx + 1).trim()
            }
        }

        val contentLen = headers["content-length"]?.toIntOrNull() ?: 0
        val body = if (contentLen > 0 && contentLen <= 40 * 1024 * 1024) {
            val buf = ByteArray(contentLen)
            var read = 0
            while (read < contentLen) {
                val n = inp.read(buf, read, contentLen - read)
                if (n <= 0) break
                read += n
            }
            buf
        } else ByteArray(0)

        return HttpReq(method, path, query, headers, body)
    }

    private fun parseQuery(q: String): Map<String, String> {
        if (q.isBlank()) return emptyMap()
        val map = mutableMapOf<String, String>()
        for (pair in q.split('&')) {
            val idx = pair.indexOf('=')
            if (idx > 0) {
                val k = URLDecoder.decode(pair.substring(0, idx), "UTF-8")
                val v = URLDecoder.decode(pair.substring(idx + 1), "UTF-8")
                map[k] = v
            }
        }
        return map
    }

    private fun dispatch(req: HttpReq, out: OutputStream) {
        if (req.method == "OPTIONS") {
            sendEmpty(out, 204, "No Content")
            return
        }
        try {
            val p = req.path
            when {
                p == "/" || p == "/index.html" -> serveAsset(out, "frontend/index.html", "text/html; charset=utf-8")
                p == "/manifest.webmanifest" -> serveAsset(out, "frontend/manifest.webmanifest", "application/json; charset=utf-8")
                p.startsWith("/static/") -> {
                    val rel = p.removePrefix("/static/").replace("..", "")
                    val mime = media.mimeForFile(File(rel))
                    serveAsset(out, "frontend/$rel", mime)
                }

                p == "/api/health" -> {
                    val tracks = db.listTracks(false, "")
                    var cached = 0
                    for (i in 0 until tracks.length()) if (tracks.getJSONObject(i).optBoolean("is_cached")) cached++
                    sendJson(
                        out, 200,
                        JSONObject()
                            .put("ok", true)
                            .put("app", "AmorikFM")
                            .put("version", "2.2.0")
                            .put("ytdlp", true)
                            .put("ffmpeg", true)
                            .put("track_count", tracks.length())
                            .put("cached_count", cached)
                    )
                }

                p.startsWith("/api/covers/") -> {
                    val fname = File(p.removePrefix("/api/covers/")).name
                    val file = File(settings.coversDir, fname)
                    if (!file.isFile) sendJson(out, 404, JSONObject().put("error", "Обложка не найдена"))
                    else sendBytes(out, 200, media.mimeForFile(file), file.readBytes())
                }

                p == "/api/playlists" && req.method == "GET" -> sendJsonArray(out, 200, db.listPlaylists())
                p == "/api/playlists" && req.method == "POST" -> {
                    val body = JSONObject(String(req.body, Charsets.UTF_8))
                    val name = body.optString("name", "").trim()
                    if (name.isEmpty()) return sendErr(out, 400, "Укажите название плейлиста")
                    val kind = body.optString("kind", "playlist")
                    val relYear = if (body.isNull("release_year")) null else body.optString("release_year")
                    val pl = db.createPlaylist(name, body.optString("description", ""), body.optString("author", "Вы"), null, null, false, kind, relYear)
                    triggerBgDrivePush()
                    sendJson(out, 200, pl)
                }

                p.matches(Regex("^/api/playlists/\\d+$")) -> {
                    val id = p.substringAfterLast("/").toLong()
                    when (req.method) {
                        "GET" -> db.getPlaylist(id)?.let { sendJson(out, 200, it) } ?: sendErr(out, 404, "Плейлист не найден")
                        "PATCH" -> {
                            val b = JSONObject(String(req.body, Charsets.UTF_8))
                            val upd = db.updatePlaylist(
                                id,
                                if (b.has("name")) b.optString("name") else null,
                                if (b.has("description")) b.optString("description") else null,
                                null,
                                if (b.has("kind") && !b.isNull("kind")) b.optString("kind") else null,
                                if (b.has("author") && !b.isNull("author")) b.optString("author") else null
                            ) ?: return sendErr(out, 404, "Плейлист не найден")
                            triggerBgDrivePush()
                            sendJson(out, 200, upd)
                        }
                        "DELETE" -> {
                            if (!db.deletePlaylist(id)) return sendErr(out, 404, "Плейлист не найден")
                            triggerBgDrivePush()
                            sendJson(out, 200, JSONObject().put("ok", true))
                        }
                        else -> sendErr(out, 405, "Method not allowed")
                    }
                }

                p.matches(Regex("^/api/playlists/\\d+/cover$")) && req.method == "POST" -> {
                    val id = p.split("/")[3].toLong()
                    val parts = parseMultipart(req)
                    val filePart = parts.find { it.name == "file" } ?: return sendErr(out, 400, "Файл не передан")
                    val ext = File(filePart.filename ?: "cover.jpg").extension.lowercase().ifEmpty { "jpg" }
                    val destName = "pl_${id}_${UUID.randomUUID().toString().take(6)}.$ext"
                    File(settings.coversDir, destName).writeBytes(filePart.bytes)
                    val upd = db.updatePlaylist(id, null, null, destName) ?: return sendErr(out, 404, "Плейлист не найден")
                    sendJson(out, 200, upd)
                }

                p.matches(Regex("^/api/playlists/\\d+/tracks$")) && req.method == "POST" -> {
                    val plId = p.split("/")[3].toLong()
                    if (db.getPlaylist(plId) == null) return sendErr(out, 404, "Плейлист не найден")
                    val b = JSONObject(String(req.body, Charsets.UTF_8))
                    if (b.has("track_id") && !b.isNull("track_id")) {
                        val tid = b.getLong("track_id")
                        val tr = db.getTrack(tid) ?: return sendErr(out, 404, "Трек не найден")
                        val added = db.addTrackToPlaylist(plId, tid)
                        triggerBgDrivePush()
                        return sendJson(out, 200, JSONObject().put("track", tr).put("added", added))
                    }
                    val item = MediaItem(
                        platform = b.optString("platform", "youtube"),
                        sourceId = b.optString("source_id", ""),
                        sourceUrl = if (b.isNull("source_url")) null else b.optString("source_url"),
                        sourceTitle = b.optString("source_title", b.optString("title")),
                        uploader = b.optString("artist", ""),
                        title = b.optString("title", "Трек"),
                        artist = b.optString("artist", "Исполнитель"),
                        durationMs = b.optLong("duration_ms", 0L),
                        thumbnail = if (b.isNull("thumbnail")) null else b.optString("thumbnail"),
                        spotifyId = if (b.isNull("spotify_id")) null else b.optString("spotify_id")
                    )
                    val autoCache = if (b.has("auto_cache") && !b.isNull("auto_cache")) b.getBoolean("auto_cache")
                    else settings.load().optBoolean("auto_download", false)
                    val tr = importSingleEntry(item, plId, autoCache)
                    triggerBgDrivePush()
                    sendJson(out, 200, JSONObject().put("track", tr).put("added", true))
                }

                p.matches(Regex("^/api/playlists/\\d+/tracks/\\d+$")) && req.method == "DELETE" -> {
                    val segs = p.split("/")
                    db.removeTrackFromPlaylist(segs[3].toLong(), segs[5].toLong())
                    triggerBgDrivePush()
                    sendJson(out, 200, JSONObject().put("ok", true))
                }

                p.matches(Regex("^/api/playlists/\\d+/reorder$")) && req.method == "PUT" -> {
                    val id = p.split("/")[3].toLong()
                    val b = JSONObject(String(req.body, Charsets.UTF_8))
                    val arr = b.getJSONArray("track_ids")
                    val ids = (0 until arr.length()).map { arr.getLong(it) }
                    db.reorderPlaylist(id, ids)
                    sendJson(out, 200, JSONObject().put("ok", true))
                }

                p.matches(Regex("^/api/playlists/\\d+/cache-all$")) && req.method == "POST" -> {
                    val plId = p.split("/")[3].toLong()
                    val pl = db.getPlaylist(plId) ?: return sendErr(out, 404, "Плейлист не найден")
                    val s = settings.load()
                    val autoVid = s.optBoolean("auto_download_video", false)
                    val ds = s.optBoolean("data_saver", false)
                    val tracks = pl.optJSONArray("tracks") ?: JSONArray()
                    val uncached = mutableListOf<Long>()
                    for (i in 0 until tracks.length()) {
                        val t = tracks.getJSONObject(i)
                        val needAud = !t.optBoolean("is_cached")
                        val needVid = autoVid && !ds && !t.optBoolean("is_video_cached") && (t.isNull("has_video") || t.optBoolean("has_video", true))
                        if (needAud || needVid) uncached.add(t.getLong("id"))
                    }
                    val jobId = startBatchJob(uncached, pl.optString("name"))
                    sendJson(out, 200, JSONObject().put("job_id", jobId).put("queued", uncached.size))
                }

                p.matches(Regex("^/api/playlists/\\d+/recommendations$")) && req.method == "GET" -> {
                    val plId = p.split("/")[3].toLong()
                    val pl = db.getPlaylist(plId) ?: return sendErr(out, 404, "Плейлист не найден")
                    val offset = req.query["offset"]?.toIntOrNull() ?: 0
                    val limit = (req.query["limit"]?.toIntOrNull() ?: 10).coerceIn(4, 24)
                    val plTracks = pl.optJSONArray("tracks") ?: JSONArray()
                    val seeds = mutableListOf<Pair<String, String>>()
                    val existingKeys = HashSet<String>()
                    val existingUrls = HashSet<String>()
                    for (i in 0 until plTracks.length()) {
                        val t = plTracks.getJSONObject(i)
                        val a = t.optString("artist", "")
                        val tt = t.optString("title", "")
                        existingKeys.add("${a.trim().lowercase()}|${tt.trim().lowercase()}")
                        if (!t.isNull("source_url")) existingUrls.add(t.optString("source_url"))
                        seeds.add(a to tt)
                    }
                    if (seeds.isEmpty()) {
                        db.listTopSeedArtists(8).forEach { seeds.add(it to "") }
                    }
                    val recs = media.playlistRecommendations(seeds, existingKeys, existingUrls, offset, limit)
                    sendJson(out, 200, JSONObject().put("playlist_id", plId).put("items", recs))
                }

                p.startsWith("/api/jobs/") -> {
                    val jid = p.removePrefix("/api/jobs/")
                    val job = jobs[jid] ?: return sendErr(out, 404, "Задача не найдена")
                    sendJson(out, 200, job.toJson())
                }

                p == "/api/tracks" && req.method == "GET" -> {
                    val liked = req.query["liked"] == "true"
                    val q = req.query["q"] ?: ""
                    sendJsonArray(out, 200, db.listTracks(liked, q))
                }

                p == "/api/tracks/upload" && req.method == "POST" -> {
                    val parts = parseMultipart(req)
                    val filePart = parts.find { it.name == "file" } ?: return sendErr(out, 400, "Файл не выбран")
                    val titlePart = parts.find { it.name == "title" }?.bytes?.toString(Charsets.UTF_8)?.trim().orEmpty()
                    val plPart = parts.find { it.name == "playlist_id" }?.bytes?.toString(Charsets.UTF_8)?.trim()?.toLongOrNull()
                    val origName = filePart.filename ?: "audio.mp3"
                    val ext = File(origName).extension.lowercase().ifEmpty { "mp3" }
                    val cleanTitle = titlePart.ifEmpty { File(origName).nameWithoutExtension }
                    val tr = db.createOrFindTrack(cleanTitle, "Локальный файл", 0L, "local", null, null, origName, null, null, null)
                    val tid = tr.getLong("id")
                    val destName = "tr_$tid.$ext"
                    val destFile = File(settings.audioDir, destName)
                    destFile.writeBytes(filePart.bytes)
                    val upd = db.updateTrackMedia(tid, audioFile = destName, audioMime = media.mimeForFile(destFile)) ?: tr
                    if (plPart != null) db.addTrackToPlaylist(plPart, tid)
                    triggerBgDrivePush()
                    sendJson(out, 200, upd)
                }

                p.matches(Regex("^/api/tracks/\\d+$")) -> {
                    val id = p.substringAfterLast("/").toLong()
                    when (req.method) {
                        "GET" -> {
                            val tr = db.getTrack(id) ?: return sendErr(out, 404, "Трек не найден")
                            sendJson(out, 200, tr)
                        }
                        "PATCH" -> {
                            val b = JSONObject(String(req.body, Charsets.UTF_8))
                            val upd = db.updateTrackMeta(
                                id,
                                if (b.has("title")) b.optString("title") else null,
                                if (b.has("artist")) b.optString("artist") else null
                            ) ?: return sendErr(out, 404, "Трек не найден")
                            triggerBgDrivePush()
                            sendJson(out, 200, upd)
                        }
                        "DELETE" -> {
                            if (!db.deleteTrack(id)) return sendErr(out, 404, "Трек не найден")
                            triggerBgDrivePush()
                            sendJson(out, 200, JSONObject().put("ok", true))
                        }
                        else -> sendErr(out, 405, "Method not allowed")
                    }
                }

                p.matches(Regex("^/api/tracks/\\d+/like$")) && req.method == "POST" -> {
                    val id = p.split("/")[3].toLong()
                    val b = if (req.body.isNotEmpty()) runCatching { JSONObject(String(req.body, Charsets.UTF_8)) }.getOrNull() else null
                    val liked = if (b != null && b.has("liked") && !b.isNull("liked")) b.getBoolean("liked") else null
                    val tr = db.toggleLike(id, liked) ?: return sendErr(out, 404, "Трек не найден")
                    triggerBgDrivePush()
                    sendJson(out, 200, tr)
                }

                p.matches(Regex("^/api/tracks/\\d+/play$")) && req.method == "POST" -> {
                    val id = p.split("/")[3].toLong()
                    val tr = db.incrementPlayCount(id) ?: return sendErr(out, 404, "Трек не найден")
                    val s = settings.load()
                    if (s.optBoolean("auto_cache_frequent", true) && tr.optLong("play_count", 0L) >= 3L && !tr.optBoolean("is_cached", false)) {
                        pool.execute { runCatching { media.cacheTrackAudio(id) } }
                    }
                    sendJson(out, 200, tr)
                }

                p.matches(Regex("^/api/tracks/\\d+/listen$")) && req.method == "POST" -> {
                    val id = p.split("/")[3].toLong()
                    val b = if (req.body.isNotEmpty()) runCatching { JSONObject(String(req.body, Charsets.UTF_8)) }.getOrNull() else null
                    val ms = b?.optLong("ms", 0L) ?: 0L
                    val tr = db.addListenMs(id, ms) ?: return sendErr(out, 404, "Трек не найден")
                    sendJson(out, 200, tr)
                }

                p == "/api/stats" && req.method == "GET" -> {
                    sendJson(out, 200, db.getListeningStats())
                }

                p == "/api/stats/reset" && req.method == "POST" -> {
                    db.resetListeningStats()
                    sendJson(out, 200, JSONObject().put("ok", true))
                }

                p.matches(Regex("^/api/tracks/\\d+/prepare$")) && req.method == "POST" -> {
                    val id = p.split("/")[3].toLong()
                    val ds = settings.load().optBoolean("data_saver", false)
                    media.resolveTrackAudioStream(id, false, ds, false)
                    sendJson(out, 200, JSONObject().put("ok", true).put("track", db.getTrack(id) ?: JSONObject.NULL))
                }

                p.matches(Regex("^/api/tracks/\\d+/cache$")) && req.method == "POST" -> {
                    val id = p.split("/")[3].toLong()
                    val b = if (req.body.isNotEmpty()) runCatching { JSONObject(String(req.body, Charsets.UTF_8)) }.getOrNull() else null
                    val fmt = b?.optString("format", "")?.takeIf { it.isNotBlank() } ?: req.query["format"]
                    val exp = if (b != null && b.has("export_music")) b.getBoolean("export_music") else null
                    sendJson(out, 200, media.cacheTrackAudio(id, fmt, exp))
                }

                p.matches(Regex("^/api/tracks/\\d+/export-music$")) && req.method == "POST" -> {
                    val id = p.split("/")[3].toLong()
                    val b = if (req.body.isNotEmpty()) runCatching { JSONObject(String(req.body, Charsets.UTF_8)) }.getOrNull() else null
                    val fmt = b?.optString("format", "")?.takeIf { it.isNotBlank() }
                    val tr = media.cacheTrackAudio(id, fmt, true)
                    val af = tr.optString("audio_file", "")
                    val file = if (af.isNotEmpty()) File(settings.audioDir, af) else null
                    val fname = if (file != null) media.sanitizeTrackFilename(tr.optString("artist", ""), tr.optString("title", "Track"), file.extension.ifEmpty { "mp3" }) else ""
                    sendJson(out, 200, JSONObject().put("ok", true).put("track", tr).put("file_name", fname).put("file_path", "Music/AmorikFM/$fname"))
                }

                p.matches(Regex("^/api/tracks/\\d+/download-file$")) && req.method == "GET" -> {
                    val id = p.split("/")[3].toLong()
                    val fmt = req.query["format"]
                    val tr = media.cacheTrackAudio(id, fmt, null)
                    val af = tr.optString("audio_file", "")
                    if (af.isBlank()) return sendErr(out, 404, "Файл не найден")
                    val f = File(settings.audioDir, af)
                    if (!f.isFile) return sendErr(out, 404, "Файл не найден")
                    val ext = f.extension.ifEmpty { "mp3" }
                    val safeName = media.sanitizeTrackFilename(tr.optString("artist", ""), tr.optString("title", "Track"), ext)
                    val encoded = java.net.URLEncoder.encode(safeName, "UTF-8").replace("+", "%20")
                    val bytes = f.readBytes()
                    val hdr = "HTTP/1.1 200 OK\r\nContent-Type: ${media.mimeForFile(f)}\r\nContent-Disposition: attachment; filename=\"track.$ext\"; filename*=UTF-8''$encoded\r\nContent-Length: ${bytes.size}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
                    out.write(hdr.toByteArray(Charsets.US_ASCII))
                    out.write(bytes)
                }

                p.matches(Regex("^/api/tracks/\\d+/lyrics$")) -> {
                    val id = p.split("/")[3].toLong()
                    if (req.method == "GET") {
                        val refresh = req.query["refresh"] == "1" || req.query["refresh"] == "true"
                        sendJson(out, 200, media.getOrFetchTrackLyrics(id, refresh))
                    } else if (req.method == "POST") {
                        val b = JSONObject(String(req.body, Charsets.UTF_8))
                        val pl = if (b.has("lyrics") && !b.isNull("lyrics")) b.optString("lyrics") else null
                        val syn = if (b.has("synced_lyrics") && !b.isNull("synced_lyrics")) b.optString("synced_lyrics") else null
                        val upd = db.saveTrackLyrics(id, pl, syn) ?: return sendErr(out, 404, "Трек не найден")
                        sendJson(out, 200, upd)
                    } else sendErr(out, 405, "Method not allowed")
                }

                p.matches(Regex("^/api/tracks/\\d+/cache-video$")) && req.method == "POST" -> {
                    val id = p.split("/")[3].toLong()
                    sendJson(out, 200, media.cacheTrackVideo(id))
                }

                p.matches(Regex("^/api/tracks/\\d+/cache-video$")) && req.method == "DELETE" -> {
                    val id = p.split("/")[3].toLong()
                    sendJson(out, 200, media.removeTrackVideoCache(id))
                }

                p.matches(Regex("^/api/tracks/\\d+/loudness$")) && req.method == "GET" -> {
                    val id = p.split("/")[3].toLong()
                    val gain = media.resolveTrackLoudnessGain(id)
                    sendJson(out, 200, JSONObject().put("ok", true).put("track_id", id).put("loudness_gain", gain))
                }

                p.matches(Regex("^/api/tracks/\\d+/source$")) && req.method == "POST" -> {
                    val id = p.split("/")[3].toLong()
                    val b = JSONObject(String(req.body, Charsets.UTF_8))
                    val tr = db.getTrack(id) ?: return sendErr(out, 404, "Трек не найден")
                    val srcUrl = b.optString("source_url")
                    val upd = db.updateTrackMedia(
                        id,
                        sourceUrl = srcUrl,
                        sourceId = if (b.isNull("source_id")) null else b.optString("source_id"),
                        sourceTitle = if (b.isNull("source_title")) null else b.optString("source_title"),
                        durationMs = b.optLong("duration_ms", 0L),
                        clearAudio = true,
                        clearVideo = true
                    ) ?: tr
                    val srcPlat = if ("soundcloud.com" in srcUrl.lowercase()) "soundcloud" else "youtube"
                    db.setTrackSourceType(id, srcPlat)
                    if (settings.load().optBoolean("auto_download", false)) {
                        media.cacheTrackAudio(id)
                    }
                    triggerBgDrivePush()
                    sendJson(out, 200, db.getTrack(id) ?: upd)
                }

                p.matches(Regex("^/api/tracks/\\d+/stream$")) -> {
                    val id = p.split("/")[3].toLong()
                    val s = settings.load()
                    val autoDl = s.optBoolean("auto_download", false)
                    val ds = s.optBoolean("data_saver", false)
                    val forceRecover = req.query["recover"] == "1" || req.query["recover"] == "true"
                    streamWithRetry(
                        out,
                        req.headers["range"],
                        resolveFn = { media.resolveTrackAudioStream(id, autoDl, ds, forceRecover) },
                        invalidateFn = { media.invalidateAudioCache(id, null, ds) },
                        recoverFn = { media.resolveTrackAudioStream(id, autoDl, ds, true) },
                        headOnly = (req.method == "HEAD")
                    )
                }

                p.matches(Regex("^/api/tracks/\\d+/video-info$")) -> {
                    val id = p.split("/")[3].toLong()
                    val force = req.query["force"] == "true"
                    val ds = settings.load().optBoolean("data_saver", false)
                    sendJson(out, 200, media.getTrackVideoInfo(id, force, ds))
                }

                p.matches(Regex("^/api/tracks/\\d+/video$")) -> {
                    val id = p.split("/")[3].toLong()
                    streamWithRetry(
                        out,
                        req.headers["range"],
                        resolveFn = { media.resolveTrackVideoStream(id) },
                        invalidateFn = { media.invalidateVideoCache(id, null) },
                        headOnly = (req.method == "HEAD")
                    )
                }

                p == "/api/media/search" -> {
                    val q = req.query["q"] ?: ""
                    val plat = req.query["platform"] ?: "all"
                    val page = req.query["page"]?.toIntOrNull() ?: 1
                    val limit = req.query["limit"]?.toIntOrNull() ?: 10
                    val list = media.searchMedia(q, plat, page, limit)
                    val arr = JSONArray().apply { list.forEach { put(it.toJson()) } }
                    sendJson(
                        out, 200,
                        JSONObject().put("query", q).put("platform", plat).put("page", page)
                            .put("has_more", list.size >= limit && page < 6).put("items", arr)
                    )
                }

                p == "/api/media/feed" -> {
                    val cat = req.query["category"] ?: "for_you"
                    val plat = req.query["platform"] ?: "all"
                    val page = req.query["page"]?.toIntOrNull() ?: 1
                    val seeds = db.listTopSeedArtists(14).toMutableList()
                    if (seeds.isEmpty()) {
                        val tracks = db.listTracks(false, "")
                        for (i in 0 until minOf(15, tracks.length())) {
                            val a = tracks.getJSONObject(i).optString("artist", "")
                            if (a.isNotBlank() && a !in seeds) seeds.add(a)
                        }
                    }
                    val list = media.discoveryFeed(cat, plat, page, seeds)
                    val arr = JSONArray().apply { list.forEach { put(it.toJson()) } }
                    sendJson(
                        out, 200,
                        JSONObject().put("category", cat).put("platform", plat).put("page", page)
                            .put("has_more", list.isNotEmpty() && page < 20).put("items", arr)
                    )
                }

                p == "/api/media/albums" -> {
                    val q = req.query["q"] ?: ""
                    val page = req.query["page"]?.toIntOrNull() ?: 1
                    val limit = req.query["limit"]?.toIntOrNull() ?: 12
                    val arr = media.searchAlbums(q, page, limit)
                    sendJson(
                        out, 200,
                        JSONObject().put("query", q).put("page", page)
                            .put("has_more", arr.length() >= limit).put("items", arr)
                    )
                }

                p == "/api/media/inspect" && req.method == "POST" -> {
                    val b = JSONObject(String(req.body, Charsets.UTF_8))
                    sendJson(out, 200, media.inspectUrl(b.optString("url", "")))
                }

                p == "/api/media/import-url" && req.method == "POST" -> {
                    val b = JSONObject(String(req.body, Charsets.UTF_8))
                    val rawUrl = b.optString("url", "")
                    if (media.classifyUrl(rawUrl) == "unknown") {
                        return sendErr(out, 400, "Укажите корректную ссылку (http:// или https://)")
                    }
                    if (b.optBoolean("async_job", false)) {
                        val jid = UUID.randomUUID().toString().replace("-", "").take(12)
                        val initPlId = if (b.has("playlist_id") && !b.isNull("playlist_id")) b.getLong("playlist_id") else null
                        val job = BatchJobState(
                            jobId = jid,
                            label = "Импорт по ссылке",
                            total = 0,
                            jobType = "import",
                            percent = 5,
                            statusText = "Подключение к источнику...",
                            playlistId = initPlId
                        )
                        jobs[jid] = job
                        pool.execute {
                            try {
                                runImportUrlCore(b, job)
                            } catch (t: Throwable) {
                                job.error = t.message ?: "Ошибка импорта"
                                job.statusText = job.error ?: "Ошибка импорта"
                                job.currentTrack = null
                                job.percent = 100
                                job.done = true
                            }
                        }
                        sendJson(out, 200, JSONObject().put("job_id", jid).put("async_job", true))
                    } else {
                        sendJson(out, 200, runImportUrlCore(b, null))
                    }
                }

                p == "/api/media/import-text" && req.method == "POST" -> {
                    val b = JSONObject(String(req.body, Charsets.UTF_8))
                    val parsed = media.parseImportText(b.optString("text", ""))
                    if (parsed.isEmpty()) return sendErr(out, 400, "Не найдено строк для импорта")
                    if (b.optBoolean("async_job", false)) {
                        val jid = UUID.randomUUID().toString().replace("-", "").take(12)
                        val initPlId = if (b.has("playlist_id") && !b.isNull("playlist_id")) b.getLong("playlist_id") else null
                        val label = b.optString("new_playlist_name", "Импорт списка").ifBlank { "Импорт списка" }
                        val job = BatchJobState(
                            jobId = jid,
                            label = label,
                            total = parsed.size,
                            jobType = "import",
                            percent = 10,
                            statusText = "Импорт списка: 0 из ${parsed.size}",
                            playlistId = initPlId
                        )
                        jobs[jid] = job
                        pool.execute {
                            try {
                                runImportTextCore(b, parsed, job)
                            } catch (t: Throwable) {
                                job.error = t.message ?: "Ошибка импорта"
                                job.statusText = job.error ?: "Ошибка импорта"
                                job.currentTrack = null
                                job.percent = 100
                                job.done = true
                            }
                        }
                        sendJson(out, 200, JSONObject().put("job_id", jid).put("async_job", true))
                    } else {
                        sendJson(out, 200, runImportTextCore(b, parsed, null))
                    }
                }

                p == "/api/media/preview" -> {
                    val url = req.query["url"] ?: return sendErr(out, 400, "Missing url")
                    val (file, mime) = media.ensurePreviewAudio(url)
                    streamTarget(out, req.headers["range"], StreamTarget.LocalFile(file, mime))
                }

                p == "/api/media/lyrics" && req.method == "GET" -> {
                    val t = req.query["title"] ?: return sendErr(out, 400, "Missing title")
                    val a = req.query["artist"] ?: ""
                    val d = req.query["duration_ms"]?.toLongOrNull() ?: 0L
                    val su = req.query["source_url"]
                    sendJson(out, 200, media.lookupExternalLyrics(t, a, d, su))
                }

                p == "/api/media/stream-external" -> {
                    val url = req.query["url"] ?: return sendErr(out, 400, "Missing url")
                    val title = req.query["title"] ?: ""
                    val artist = req.query["artist"] ?: ""
                    val forceRecover = req.query["recover"] == "1" || req.query["recover"] == "true"
                    val ds = settings.load().optBoolean("data_saver", false)
                    streamWithRetry(
                        out,
                        req.headers["range"],
                        resolveFn = { media.resolveExternalAudioStream(url, ds, title, artist, forceRecover) },
                        invalidateFn = { media.invalidateAudioCache(null, url, ds) },
                        recoverFn = { media.resolveExternalAudioStream(url, ds, title, artist, true) },
                        headOnly = (req.method == "HEAD")
                    )
                }

                p == "/api/media/video-info-external" -> {
                    val url = req.query["url"] ?: return sendErr(out, 400, "Missing url")
                    val force = req.query["force"] == "true"
                    val ds = settings.load().optBoolean("data_saver", false)
                    sendJson(out, 200, media.getExternalVideoInfo(url, force, ds))
                }

                p == "/api/media/video-external" -> {
                    val url = req.query["url"] ?: return sendErr(out, 400, "Missing url")
                    streamWithRetry(
                        out,
                        req.headers["range"],
                        resolveFn = { media.resolveExternalVideoStream(url) },
                        invalidateFn = { media.invalidateVideoCache(null, url) },
                        headOnly = (req.method == "HEAD")
                    )
                }

                p == "/api/media/cover-proxy" -> {
                    val url = req.query["url"] ?: return sendErr(out, 400, "Missing url")
                    val fname = media.downloadCoverImage(url, "ext_${media.sha16(url)}")
                        ?: return sendErr(out, 404, "Не удалось загрузить обложку")
                    sendBytes(out, 200, "image/jpeg", File(settings.coversDir, fname).readBytes())
                }

                p == "/api/profile/export" && req.method == "GET" -> {
                    val incTheme = req.query["include_theme"] != "false"
                    val s = settings.load()
                    val snap = if (incTheme) {
                        db.exportProfileSnapshot(s.optString("theme", "amorik"), s.optJSONObject("custom_colors"))
                    } else {
                        db.exportProfileSnapshot(null, null)
                    }
                    val bytes = snap.toString(2).toByteArray(Charsets.UTF_8)
                    val hdr = "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Disposition: attachment; filename=\"amorikfm-profile.json\"\r\nContent-Length: ${bytes.size}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
                    out.write(hdr.toByteArray(Charsets.US_ASCII))
                    out.write(bytes)
                }

                p == "/api/profile/import" && req.method == "POST" -> {
                    val raw = JSONObject(String(req.body, Charsets.UTF_8))
                    val mode = raw.optString("mode", "merge").lowercase()
                    val replace = mode == "replace"
                    val applyTheme = raw.optBoolean("apply_theme", true)
                    val snap = raw.optJSONObject("snapshot") ?: raw
                    var appliedTheme: Any = JSONObject.NULL
                    if (applyTheme && (snap.has("theme") || snap.has("custom_colors"))) {
                        val patch = JSONObject()
                        if (snap.has("theme") && !snap.isNull("theme")) {
                            val t = snap.optString("theme")
                            patch.put("theme", t)
                            appliedTheme = t
                        }
                        if (snap.has("custom_colors") && !snap.isNull("custom_colors")) {
                            patch.put("custom_colors", snap.getJSONObject("custom_colors"))
                        }
                        settings.update(patch)
                    }
                    val (addedPls, addedTrs) = db.importProfileSnapshot(snap, replace)
                    sendJson(
                        out, 200,
                        JSONObject()
                            .put("ok", true)
                            .put("mode", if (replace) "replace" else "merge")
                            .put("added_playlists", addedPls)
                            .put("added_tracks", addedTrs)
                            .put("applied_theme", appliedTheme)
                    )
                }

                p == "/api/settings" && req.method == "GET" -> sendJson(out, 200, settings.toPublicJson())
                p == "/api/settings" && req.method == "PUT" -> {
                    settings.update(JSONObject(String(req.body, Charsets.UTF_8)))
                    sendJson(out, 200, settings.toPublicJson())
                }
                p == "/api/settings/background" && req.method == "POST" -> {
                    val parts = parseMultipart(req)
                    val filePart = parts.find { it.name == "file" } ?: return sendErr(out, 400, "Изображение не выбрано")
                    val ext = File(filePart.filename ?: "bg.jpg").extension.lowercase().ifEmpty { "jpg" }
                    val destName = "custom_bg_${UUID.randomUUID().toString().take(6)}.$ext"
                    File(settings.coversDir, destName).writeBytes(filePart.bytes)
                    val cur = settings.load()
                    val old = cur.optString("custom_bg_file", "")
                    if (old.isNotBlank() && !cur.isNull("custom_bg_file")) File(settings.coversDir, old).delete()
                    cur.put("custom_bg_file", destName)
                    settings.save(cur)
                    sendJson(out, 200, settings.toPublicJson())
                }
                p == "/api/settings/background" && req.method == "DELETE" -> {
                    val cur = settings.load()
                    val old = cur.optString("custom_bg_file", "")
                    if (old.isNotBlank() && !cur.isNull("custom_bg_file")) File(settings.coversDir, old).delete()
                    cur.put("custom_bg_file", JSONObject.NULL)
                    settings.save(cur)
                    sendJson(out, 200, settings.toPublicJson())
                }
                p == "/api/settings/clear-video-cache" && req.method == "POST" -> {
                    var removed = 0
                    settings.videoDir.listFiles()?.forEach { if (it.isFile && it.delete()) removed++ }
                    db.clearVideoFiles()
                    sendJson(out, 200, JSONObject().put("ok", true).put("removed", removed))
                }

                p == "/api/app/update-check" && req.method == "GET" -> {
                    sendJson(out, 200, checkGithubUpdate())
                }

                p == "/api/app/update-install" && req.method == "POST" -> {
                    val body = if (req.body.isNotEmpty()) runCatching { JSONObject(String(req.body, Charsets.UTF_8)) }.getOrNull() else null
                    val dlUrl = body?.optString("download_url", "")?.takeIf { it.startsWith("http") }
                        ?: checkGithubUpdate().optString("download_url", "")
                    if (!dlUrl.startsWith("http")) return sendErr(out, 400, "Ссылка на обновление не найдена")
                    sendJson(out, 200, installApkUpdate(dlUrl))
                }

                p == "/api/app/repair-covers" && req.method == "POST" -> {
                    val fixed = media.repairLegacyCoversIfNeeded()
                    sendJson(out, 200, JSONObject().put("ok", true).put("repaired", fixed))
                }

                p == "/api/share" && req.method == "POST" -> {
                    val token = UUID.randomUUID().toString().replace("-", "").take(10)
                    if (shares.size > 64) shares.clear()
                    shares[token] = String(req.body, Charsets.UTF_8)
                    sendJson(out, 200, JSONObject().put("ok", true).put("token", token).put("port", port).put("path", "/api/share/$token"))
                }

                p.startsWith("/api/share/") && p != "/api/share/decode-qr" && req.method == "GET" -> {
                    val token = p.removePrefix("/api/share/")
                    val raw = shares[token] ?: return sendErr(out, 404, "Общая ссылка не найдена")
                    sendJson(out, 200, JSONObject(raw))
                }

                p == "/api/share/decode-qr" && req.method == "POST" -> {
                    val parts = parseMultipart(req)
                    val filePart = parts.find { it.name == "file" } ?: return sendErr(out, 400, "Выберите изображение с QR-кодом")
                    val text = media.decodeQrImageBytes(filePart.bytes)
                        ?: return sendErr(out, 400, "QR-код на изображении не распознан")
                    sendJson(out, 200, JSONObject().put("ok", true).put("text", text))
                }

                p == "/api/native/playback-state" && req.method == "POST" -> {
                    sendJson(out, 200, JSONObject().put("ok", true))
                }

                p == "/api/native/pending-link" && req.method == "GET" -> {
                    val link = pendingDeepLink
                    pendingDeepLink = null
                    sendJson(out, 200, JSONObject().put("link", link ?: JSONObject.NULL))
                }

                else -> sendErr(out, 404, "Not found")
            }
        } catch (t: Throwable) {
            sendErr(out, 500, t.message ?: "Внутренняя ошибка")
        }
    }

    private fun runImportUrlCore(b: JSONObject, job: BatchJobState?): JSONObject {
        job?.let {
            it.percent = 10
            it.statusText = "Чтение ссылки и списка треков..."
        }
        val info = media.inspectUrl(b.optString("url", ""))
        var plId = if (b.has("playlist_id") && !b.isNull("playlist_id")) b.getLong("playlist_id") else null
        val newName = if (b.has("new_playlist_name") && !b.isNull("new_playlist_name")) b.optString("new_playlist_name") else null
        val items = info.optJSONArray("items") ?: JSONArray()
        job?.let {
            it.total = items.length()
            it.percent = 20
            it.statusText = if (items.length() > 1) "Найдено треков: ${items.length()}. Подготовка..." else "Подготовка трека..."
        }
        if (plId == null && (info.optString("kind") == "playlist" || info.optString("kind") == "album" || !newName.isNullOrBlank())) {
            val plTitle = newName?.takeIf { it.isNotBlank() } ?: info.optString("title", "Плейлист")
            val covFile = media.downloadCoverImage(if (info.isNull("cover_url")) null else info.optString("cover_url"), "pl_${UUID.randomUUID().toString().take(8)}")
            val kindStr = if (info.optString("kind") == "album") "album" else "playlist"
            val relYear = if (info.isNull("release_year")) null else info.optString("release_year")
            plId = db.createPlaylist(plTitle, "", info.optString("author", "Импорт"), covFile, null, false, kindStr, relYear).getLong("id")
        }
        job?.let {
            it.playlistId = plId
            it.percent = 25
            it.statusText = "Импорт треков: 0 из ${items.length().coerceAtLeast(1)}"
        }
        val autoCache = if (b.has("auto_cache") && !b.isNull("auto_cache")) b.getBoolean("auto_cache") else settings.load().optBoolean("auto_download", false)
        val parsedList = (0 until items.length()).map { i ->
            val it = items.getJSONObject(i)
            MediaItem(
                platform = it.optString("platform", "youtube"),
                sourceId = it.optString("source_id", ""),
                sourceUrl = if (it.isNull("source_url")) null else it.optString("source_url"),
                sourceTitle = it.optString("source_title", it.optString("title")),
                uploader = it.optString("uploader", ""),
                title = it.optString("title", "Трек"),
                artist = it.optString("artist", ""),
                durationMs = it.optLong("duration_ms", 0L),
                thumbnail = if (it.isNull("thumbnail")) null else it.optString("thumbnail"),
                spotifyId = if (it.isNull("spotify_id")) null else it.optString("spotify_id")
            )
        }
        val isSingle = parsedList.size == 1
        val imported = importEntriesConcurrent(parsedList, plId, autoCache && isSingle, job)
        var followJobId: String? = null
        if (autoCache && !isSingle && imported.length() > 0) {
            val uncached = (0 until imported.length()).mapNotNull { idx ->
                val t = imported.getJSONObject(idx)
                if (!t.optBoolean("is_cached")) t.getLong("id") else null
            }
            if (uncached.isNotEmpty()) followJobId = startBatchJob(uncached, info.optString("title", "Импорт"))
        }
        job?.let {
            it.completed = imported.length()
            it.percent = 100
            it.currentTrack = null
            it.playlistId = plId
            it.followUpJobId = followJobId
            it.statusText = "Импортировано треков: ${imported.length()}"
            it.done = true
        }
        triggerBgDrivePush()
        return JSONObject().put("kind", info.optString("kind")).put("playlist_id", plId ?: JSONObject.NULL)
            .put("tracks", imported).put("job_id", followJobId ?: JSONObject.NULL)
    }

    private fun runImportTextCore(b: JSONObject, parsed: List<Triple<String, String, Long>>, job: BatchJobState?): JSONObject {
        val plId = if (b.has("playlist_id") && !b.isNull("playlist_id")) b.getLong("playlist_id") else {
            db.createPlaylist(b.optString("new_playlist_name", "Импорт списка").ifBlank { "Импорт списка" }, "", "Импорт").getLong("id")
        }
        job?.let {
            it.playlistId = plId
            it.total = parsed.size
            it.percent = 20
        }
        val entries = parsed.map { (artist, title, dur) ->
            MediaItem("spotify_import", "", null, title, artist, title, artist.ifEmpty { "Неизвестный исполнитель" }, dur, null)
        }
        val imported = importEntriesConcurrent(entries, plId, false, job)
        job?.let {
            it.completed = imported.length()
            it.percent = 100
            it.currentTrack = null
            it.statusText = "Импортировано треков: ${imported.length()}"
            it.done = true
        }
        triggerBgDrivePush()
        return JSONObject().put("kind", "playlist").put("playlist_id", plId).put("tracks", imported)
    }

    private fun importEntriesConcurrent(
        entries: List<MediaItem>,
        playlistId: Long?,
        autoCache: Boolean,
        job: BatchJobState? = null
    ): JSONArray {
        if (entries.isEmpty()) return JSONArray()
        val total = entries.size.coerceAtLeast(1)
        if (entries.size > 40) {
            val out = JSONArray()
            var doneCnt = 0
            for (chunk in entries.chunked(400)) {
                val inserted = db.bulkImportTracksToPlaylist(playlistId, chunk)
                for (k in 0 until inserted.length()) out.put(inserted.getJSONObject(k))
                doneCnt += chunk.size
                val lastItem = chunk.last()
                job?.let { j ->
                    synchronized(j) {
                        j.completed = doneCnt
                        j.currentTrack = "${lastItem.artist} — ${lastItem.title}"
                        j.percent = (25 + ((doneCnt * 70) / total)).coerceAtMost(95)
                        j.statusText = "Импорт треков: $doneCnt из $total"
                    }
                }
            }
            return out
        }

        val workers = minOf(6, entries.size)
        val exec = Executors.newFixedThreadPool(workers)
        val latch = CountDownLatch(entries.size)
        val resolved = arrayOfNulls<MediaItem>(entries.size)
        val covBytesMap = ConcurrentHashMap<Int, String>()
        val ds = settings.load().optBoolean("data_saver", false)

        for (i in entries.indices) {
            val raw = entries[i]
            exec.execute {
                try {
                    var finalEntry = raw
                    if (raw.sourceUrl.isNullOrBlank() || raw.platform == "spotify_import") {
                        val best = media.resolveBestMatch(raw.title, raw.artist, raw.durationMs)
                        if (best != null && !best.sourceUrl.isNullOrBlank()) {
                            finalEntry = raw.copy(
                                platform = best.platform,
                                sourceId = best.sourceId,
                                sourceUrl = best.sourceUrl,
                                sourceTitle = best.sourceTitle,
                                thumbnail = raw.thumbnail ?: best.thumbnail
                            )
                        }
                    }
                    val thumbUrl = finalEntry.thumbnail
                    if (!ds && !thumbUrl.isNullOrBlank()) {
                        media.downloadCoverHashed(thumbUrl)?.let {
                            covBytesMap[i] = it
                        }
                    }
                    resolved[i] = finalEntry
                    job?.let { j ->
                        synchronized(j) {
                            j.completed++
                            j.currentTrack = "${finalEntry.artist} — ${finalEntry.title}"
                            val doneCnt = j.completed + j.failed
                            j.percent = (25 + ((doneCnt * 70) / total)).coerceAtMost(95)
                            j.statusText = "Импорт треков: $doneCnt из $total"
                        }
                    }
                } catch (_: Throwable) {
                    resolved[i] = raw
                    job?.let { j ->
                        synchronized(j) {
                            j.failed++
                            val doneCnt = j.completed + j.failed
                            j.percent = (25 + ((doneCnt * 70) / total)).coerceAtMost(95)
                            j.statusText = "Импорт треков: $doneCnt из $total"
                        }
                    }
                } finally {
                    latch.countDown()
                }
            }
        }
        latch.await(120, TimeUnit.SECONDS)
        exec.shutdown()

        val out = JSONArray()
        for (i in entries.indices) {
            val entry = resolved[i] ?: entries[i]
            var tr = db.createOrFindTrack(
                entry.title, entry.artist, entry.durationMs, entry.platform,
                entry.sourceUrl, entry.sourceId.ifEmpty { null }, entry.sourceTitle,
                covBytesMap[i], entry.thumbnail, entry.spotifyId
            )
            val tid = tr.getLong("id")
            if (tr.optString("source_type") == "spotify_import" && entry.platform != "spotify_import" && !entry.sourceUrl.isNullOrBlank()) {
                db.updateTrackMedia(tid, sourceUrl = entry.sourceUrl, sourceId = entry.sourceId.ifEmpty { null }, sourceTitle = entry.sourceTitle)
                db.setTrackSourceType(tid, entry.platform)?.let { tr = it }
            }
            val curCov = if (tr.isNull("cover_url")) "" else tr.optString("cover_url", "")
            val needCovReplace = tr.isNull("cover_file") || curCov.contains("/api/covers/tr_")
            if (covBytesMap[i] != null && needCovReplace) {
                db.updateTrackCover(tid, covBytesMap[i], entry.thumbnail)?.let { tr = it }
            }
            if (playlistId != null) db.addTrackToPlaylist(playlistId, tid)
            if (autoCache && !tr.optBoolean("is_cached")) tr = media.cacheTrackAudio(tid)
            out.put(tr)
        }
        return out
    }

    private fun importSingleEntry(entry: MediaItem, playlistId: Long?, autoCache: Boolean): JSONObject {
        var finalEntry = entry
        if (entry.sourceUrl.isNullOrBlank() || entry.platform == "spotify_import") {
            val best = media.resolveBestMatch(entry.title, entry.artist, entry.durationMs)
            if (best != null && !best.sourceUrl.isNullOrBlank()) {
                finalEntry = entry.copy(
                    platform = best.platform,
                    sourceId = best.sourceId,
                    sourceUrl = best.sourceUrl,
                    sourceTitle = best.sourceTitle,
                    thumbnail = entry.thumbnail ?: best.thumbnail
                )
            }
        }
        var tr = db.createOrFindTrack(
            finalEntry.title, finalEntry.artist, finalEntry.durationMs, finalEntry.platform,
            finalEntry.sourceUrl, finalEntry.sourceId.ifEmpty { null }, finalEntry.sourceTitle,
            null, finalEntry.thumbnail, finalEntry.spotifyId
        )
        val tid = tr.getLong("id")
        val ds = settings.load().optBoolean("data_saver", false)
        val curCov = if (tr.isNull("cover_url")) "" else tr.optString("cover_url", "")
        if (!ds && !finalEntry.thumbnail.isNullOrBlank() && (tr.isNull("cover_file") || curCov.contains("/api/covers/tr_"))) {
            media.downloadCoverHashed(finalEntry.thumbnail)?.let { cov ->
                db.updateTrackCover(tid, cov, finalEntry.thumbnail)?.let { tr = it }
            }
        }
        if (playlistId != null) db.addTrackToPlaylist(playlistId, tid)
        if (autoCache && !tr.optBoolean("is_cached")) tr = media.cacheTrackAudio(tid)
        return tr
    }

    private fun startBatchJob(trackIds: List<Long>, label: String): String {
        val jid = UUID.randomUUID().toString().replace("-", "").take(12)
        val job = BatchJobState(jid, label, trackIds.size, done = trackIds.isEmpty())
        jobs[jid] = job
        if (trackIds.isNotEmpty()) {
            pool.execute {
                val workers = minOf(5, trackIds.size)
                val exec = Executors.newFixedThreadPool(workers)
                val latch = CountDownLatch(trackIds.size)
                for (tid in trackIds) {
                    exec.execute {
                        try {
                            db.getTrack(tid)?.let { job.currentTrack = "${it.optString("artist")} — ${it.optString("title")}" }
                            media.cacheTrackAudio(tid)
                            synchronized(job) {
                                job.completed++
                                val doneCnt = job.completed + job.failed
                                job.percent = ((doneCnt * 100) / job.total.coerceAtLeast(1)).coerceAtMost(100)
                                job.statusText = "$doneCnt из ${job.total}"
                            }
                        } catch (_: Throwable) {
                            synchronized(job) {
                                job.failed++
                                val doneCnt = job.completed + job.failed
                                job.percent = ((doneCnt * 100) / job.total.coerceAtLeast(1)).coerceAtMost(100)
                                job.statusText = "$doneCnt из ${job.total}"
                            }
                        } finally {
                            latch.countDown()
                        }
                    }
                }
                latch.await(30, TimeUnit.MINUTES)
                exec.shutdown()
                job.currentTrack = null
                job.percent = 100
                job.statusText = "Скачано ${job.completed} из ${job.total}"
                job.done = true
            }
        }
        return jid
    }

    private fun triggerBgDrivePush() {}

    private fun streamTarget(out: OutputStream, rangeHeader: String?, target: StreamTarget, headOnly: Boolean = false) {
        when (target) {
            is StreamTarget.LocalFile -> {
                val f = target.file
                val size = f.length()
                val range = parseRange(rangeHeader, size)
                if (range != null) {
                    val (start, end) = range
                    val len = (end - start + 1).toLong()
                    val hdr = buildString {
                        append("HTTP/1.1 206 Partial Content\r\n")
                        append("Content-Type: ${target.mime}\r\n")
                        append("Accept-Ranges: bytes\r\n")
                        append("Content-Range: bytes $start-$end/$size\r\n")
                        append("Content-Length: $len\r\n")
                        append("Connection: close\r\n\r\n")
                    }
                    out.write(hdr.toByteArray(Charsets.US_ASCII))
                    if (headOnly) return
                    RandomAccessFile(f, "r").use { raf ->
                        raf.seek(start)
                        val buf = ByteArray(16384)
                        var rem = len
                        while (rem > 0L) {
                            val n = raf.read(buf, 0, minOf(buf.size.toLong(), rem).toInt())
                            if (n <= 0) break
                            out.write(buf, 0, n)
                            rem -= n
                        }
                    }
                } else {
                    val hdr = buildString {
                        append("HTTP/1.1 200 OK\r\n")
                        append("Content-Type: ${target.mime}\r\n")
                        append("Accept-Ranges: bytes\r\n")
                        append("Content-Length: $size\r\n")
                        append("Connection: close\r\n\r\n")
                    }
                    out.write(hdr.toByteArray(Charsets.US_ASCII))
                    if (headOnly) return
                    f.inputStream().use { inp -> inp.copyTo(out, 16384) }
                }
            }

            is StreamTarget.Remote -> {
                executeRemoteStream(target, rangeHeader).use { resp ->
                    writeRemoteResponse(resp, target.info.mime, out, headOnly)
                }
            }
        }
    }

    private fun streamWithRetry(
        out: OutputStream,
        rangeHeader: String?,
        resolveFn: () -> StreamTarget,
        invalidateFn: () -> Unit,
        recoverFn: (() -> StreamTarget)? = null,
        headOnly: Boolean = false
    ) {
        val first = resolveFn()
        if (first is StreamTarget.LocalFile) {
            streamTarget(out, rangeHeader, first, headOnly)
            return
        }
        val t1 = first as StreamTarget.Remote
        val resp1 = runCatching { executeRemoteStream(t1, rangeHeader) }.getOrNull()
        if (resp1 == null || resp1.code == 403 || resp1.code == 410 || resp1.code >= 500) {
            runCatching { resp1?.close() }
            invalidateFn()
            val second = resolveFn()
            if (second is StreamTarget.LocalFile) {
                streamTarget(out, rangeHeader, second, headOnly)
                return
            }
            val t2 = second as StreamTarget.Remote
            val resp2 = runCatching { executeRemoteStream(t2, rangeHeader) }.getOrNull()
            if ((resp2 == null || resp2.code == 403 || resp2.code == 410 || resp2.code >= 500) && recoverFn != null) {
                runCatching { resp2?.close() }
                val recovered = recoverFn()
                if (recovered is StreamTarget.LocalFile) {
                    streamTarget(out, rangeHeader, recovered, headOnly)
                    return
                }
                val t3 = recovered as StreamTarget.Remote
                executeRemoteStream(t3, rangeHeader).use { resp3 ->
                    writeRemoteResponse(resp3, t3.info.mime, out, headOnly)
                }
                return
            }
            if (resp2 != null) {
                resp2.use { r -> writeRemoteResponse(r, t2.info.mime, out, headOnly) }
            } else {
                executeRemoteStream(t2, rangeHeader).use { r -> writeRemoteResponse(r, t2.info.mime, out, headOnly) }
            }
            return
        }
        resp1.use { r -> writeRemoteResponse(r, t1.info.mime, out, headOnly) }
    }

    private fun executeRemoteStream(target: StreamTarget.Remote, rangeHeader: String?): okhttp3.Response {
        val sc = OkHttpDownloader.getInstance().streamClient
        var reqRange = rangeHeader
        if ("googlevideo.com" in target.info.url && !rangeHeader.isNullOrBlank() && rangeHeader.trim().endsWith("-")) {
            val start = rangeHeader.trim().removePrefix("bytes=").removeSuffix("-").toLongOrNull()
            if (start != null) {
                reqRange = "bytes=$start-${start + 6L * 1024L * 1024L - 1L}"
            }
        }
        val rb = Request.Builder().url(target.info.url)
        target.info.headers.forEach { (k, v) -> rb.header(k, v) }
        if (!reqRange.isNullOrBlank()) rb.header("Range", reqRange)
        val resp = sc.newCall(rb.build()).execute()
        if (resp.code == 416 && reqRange != rangeHeader) {
            resp.close()
            val retryRb = Request.Builder().url(target.info.url)
            target.info.headers.forEach { (k, v) -> retryRb.header(k, v) }
            if (!rangeHeader.isNullOrBlank()) retryRb.header("Range", rangeHeader)
            return sc.newCall(retryRb.build()).execute()
        }
        return resp
    }

    private fun writeRemoteResponse(resp: okhttp3.Response, mime: String, out: OutputStream, headOnly: Boolean = false) {
        val status = if (resp.code == 206) "206 Partial Content" else if (resp.isSuccessful) "200 OK" else "${resp.code} Error"
        val hdr = buildString {
            append("HTTP/1.1 $status\r\n")
            append("Content-Type: $mime\r\n")
            append("Accept-Ranges: bytes\r\n")
            resp.header("Content-Length")?.let { append("Content-Length: $it\r\n") }
            resp.header("Content-Range")?.let { append("Content-Range: $it\r\n") }
            append("Cache-Control: no-cache\r\n")
            append("Connection: close\r\n\r\n")
        }
        out.write(hdr.toByteArray(Charsets.US_ASCII))
        if (headOnly) return
        resp.body?.byteStream()?.use { inp -> inp.copyTo(out, 16384) }
    }

    private fun parseSemver(raw: String): Triple<Int, Int, Int> {
        val clean = raw.trim().removePrefix("v").substringBefore("-").substringBefore("+")
        val parts = clean.split(".").mapNotNull { it.toIntOrNull() }
        return Triple(parts.getOrElse(0) { 0 }, parts.getOrElse(1) { 0 }, parts.getOrElse(2) { 0 })
    }

    private fun isNewerSemver(latest: String, current: String): Boolean {
        val a = parseSemver(latest)
        val b = parseSemver(current)
        if (a.first != b.first) return a.first > b.first
        if (a.second != b.second) return a.second > b.second
        return a.third > b.third
    }

    private fun checkGithubUpdate(): JSONObject {
        val curVer = "2.2.0"
        val client = OkHttpDownloader.getInstance().client
        val repo = "playaemor/AmorikFM"

        // 1) Primary: follow /releases/latest redirect (zero GitHub API rate limit, exact published tag)
        runCatching {
            val req = Request.Builder()
                .url("https://github.com/$repo/releases/latest")
                .head()
                .header("User-Agent", "AmorikFM/$curVer")
                .build()
            client.newCall(req).execute().use { resp ->
                if (resp.isSuccessful) {
                    val finalUrl = resp.request.url.toString()
                    if ("/releases/tag/" in finalUrl) {
                        val tag = finalUrl.substringAfterLast("/releases/tag/").substringBefore('?').substringBefore('#').trim()
                        val latest = tag.removePrefix("v")
                        val parsed = parseSemver(latest)
                        if (latest.isNotEmpty() && (parsed.first > 0 || parsed.second > 0 || parsed.third > 0)) {
                            val assetUrl = "https://github.com/$repo/releases/download/$tag/AmorikFM.apk"
                            val assetOk = runCatching {
                                val hReq = Request.Builder().url(assetUrl).head().header("User-Agent", "AmorikFM/$curVer").build()
                                client.newCall(hReq).execute().use { it.isSuccessful }
                            }.getOrDefault(false)
                            val dlUrl = if (assetOk) assetUrl else null
                            val notes = runCatching {
                                val nReq = Request.Builder()
                                    .url("https://raw.githubusercontent.com/$repo/$tag/version.json")
                                    .header("User-Agent", "AmorikFM/$curVer")
                                    .build()
                                client.newCall(nReq).execute().use { nr ->
                                    if (nr.isSuccessful) JSONObject(nr.body?.string() ?: "{}").optString("notes", "") else ""
                                }
                            }.getOrDefault("")
                            return JSONObject()
                                .put("app_version", curVer)
                                .put("latest_version", latest)
                                .put("has_update", isNewerSemver(latest, curVer))
                                .put("download_url", dlUrl ?: JSONObject.NULL)
                                .put("release_url", finalUrl)
                                .put("notes", notes)
                                .put("can_auto_install", dlUrl != null)
                        }
                    }
                }
            }
        }

        // 2) Secondary: GitHub REST API
        runCatching {
            val req = Request.Builder()
                .url("https://api.github.com/repos/$repo/releases/latest")
                .header("User-Agent", "AmorikFM/$curVer")
                .header("Accept", "application/vnd.github+json")
                .build()
            client.newCall(req).execute().use { resp ->
                if (resp.isSuccessful) {
                    val body = resp.body?.string() ?: "{}"
                    val valObj = JSONObject(body)
                    val latest = valObj.optString("tag_name", curVer).removePrefix("v")
                    var dlUrl: String? = null
                    val assets = valObj.optJSONArray("assets") ?: JSONArray()
                    for (i in 0 until assets.length()) {
                        val a = assets.getJSONObject(i)
                        if (a.optString("name").equals("AmorikFM.apk", ignoreCase = true)) {
                            dlUrl = a.optString("browser_download_url").takeIf { it.startsWith("http") }
                            break
                        }
                    }
                    return JSONObject()
                        .put("app_version", curVer)
                        .put("latest_version", latest)
                        .put("has_update", isNewerSemver(latest, curVer))
                        .put("download_url", dlUrl ?: JSONObject.NULL)
                        .put("release_url", valObj.optString("html_url", "https://github.com/$repo/releases"))
                        .put("notes", valObj.optString("body", ""))
                        .put("can_auto_install", dlUrl != null)
                }
            }
        }

        // 3) Last resort: version.json on main, ALWAYS pinned to the exact tag URL
        val verReq = Request.Builder()
            .url("https://raw.githubusercontent.com/$repo/main/version.json")
            .header("User-Agent", "AmorikFM/$curVer")
            .build()
        client.newCall(verReq).execute().use { resp ->
            if (!resp.isSuccessful) throw IllegalStateException("GitHub вернул HTTP ${resp.code}")
            val valObj = JSONObject(resp.body?.string() ?: "{}")
            val latest = valObj.optString("version", curVer).removePrefix("v")
            val tagAssetUrl = "https://github.com/$repo/releases/download/v$latest/AmorikFM.apk"
            val headOk = runCatching {
                val hReq = Request.Builder().url(tagAssetUrl).head().header("User-Agent", "AmorikFM/$curVer").build()
                client.newCall(hReq).execute().use { it.isSuccessful }
            }.getOrDefault(false)
            val dlUrl = if (headOk) tagAssetUrl else null
            return JSONObject()
                .put("app_version", curVer)
                .put("latest_version", latest)
                .put("has_update", isNewerSemver(latest, curVer))
                .put("download_url", dlUrl ?: JSONObject.NULL)
                .put("release_url", valObj.optString("release_url", "https://github.com/$repo/releases"))
                .put("notes", valObj.optString("notes", ""))
                .put("can_auto_install", dlUrl != null)
        }
    }

    private fun installApkUpdate(downloadUrl: String): JSONObject {
        val updatesDir = File(context.cacheDir, "updates").apply { mkdirs() }
        val apkOut = File(updatesDir, "AmorikFM_update.apk")
        val tmpOut = File(updatesDir, "AmorikFM_update.apk.part")
        tmpOut.delete()
        val dlClient = OkHttpDownloader.getInstance().client.newBuilder()
            .readTimeout(180, TimeUnit.SECONDS)
            .build()
        val req = Request.Builder().url(downloadUrl).header("User-Agent", "AmorikFM/2.2.0").build()
        dlClient.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) throw IllegalStateException("Ошибка скачивания APK (HTTP ${resp.code})")
            resp.body?.byteStream()?.use { inp ->
                tmpOut.outputStream().buffered(65536).use { fout -> inp.copyTo(fout) }
            } ?: throw IllegalStateException("Пустой APK")
        }
        if (tmpOut.length() < 500_000L) {
            tmpOut.delete()
            throw IllegalStateException("Скачанный APK повреждён")
        }
        apkOut.delete()
        if (!tmpOut.renameTo(apkOut)) {
            tmpOut.copyTo(apkOut, overwrite = true)
            tmpOut.delete()
        }
        val handler = AmorikApplication.apkInstallHandler
            ?: throw IllegalStateException("Откройте приложение на экране и повторите установку")
        handler.invoke(apkOut)
        return JSONObject().put("ok", true).put("android_installer", true)
    }

    private fun parseRange(hdr: String?, total: Long): Pair<Long, Long>? {
        if (hdr.isNullOrBlank() || total <= 0) return null
        val m = Regex("bytes=(\\d*)-(\\d*)").find(hdr) ?: return null
        val sStr = m.groupValues[1]
        val eStr = m.groupValues[2]
        val start = sStr.toLongOrNull() ?: return null
        val end = eStr.toLongOrNull()?.coerceAtMost(total - 1) ?: minOf(total - 1, start + 1024 * 1024 - 1)
        return if (start <= end && start < total) start to end else null
    }

    private data class MultipartField(val name: String, val filename: String?, val bytes: ByteArray)

    private fun parseMultipart(req: HttpReq): List<MultipartField> {
        val ct = req.headers["content-type"] ?: return emptyList()
        val bMatch = Regex("boundary=([^;\\s\"]+)").find(ct) ?: return emptyList()
        val boundaryBytes = ("--" + bMatch.groupValues[1]).toByteArray(Charsets.ISO_8859_1)
        val out = mutableListOf<MultipartField>()
        val data = req.body
        var pos = indexOfBytes(data, boundaryBytes, 0)
        while (pos >= 0) {
            pos += boundaryBytes.size
            if (pos + 2 <= data.size && data[pos] == '-'.code.toByte() && data[pos + 1] == '-'.code.toByte()) break
            if (pos + 2 <= data.size && data[pos] == '\r'.code.toByte()) pos += 2
            val headerEnd = indexOfBytes(data, "\r\n\r\n".toByteArray(), pos)
            if (headerEnd < 0) break
            val headerTxt = String(data, pos, headerEnd - pos, Charsets.UTF_8)
            val bodyStart = headerEnd + 4
            val nextBoundary = indexOfBytes(data, boundaryBytes, bodyStart)
            if (nextBoundary < 0) break
            var bodyEnd = nextBoundary
            if (bodyEnd >= 2 && data[bodyEnd - 2] == '\r'.code.toByte() && data[bodyEnd - 1] == '\n'.code.toByte()) {
                bodyEnd -= 2
            }
            val name = Regex("name=\"([^\"]+)\"").find(headerTxt)?.groupValues?.get(1) ?: ""
            val fname = Regex("filename=\"([^\"]+)\"").find(headerTxt)?.groupValues?.get(1)
            out.add(MultipartField(name, fname, data.copyOfRange(bodyStart, bodyEnd)))
            pos = nextBoundary
        }
        return out
    }

    private fun indexOfBytes(haystack: ByteArray, needle: ByteArray, from: Int): Int {
        outer@ for (i in from..(haystack.size - needle.size)) {
            for (j in needle.indices) {
                if (haystack[i + j] != needle[j]) continue@outer
            }
            return i
        }
        return -1
    }

    private fun serveAsset(out: OutputStream, path: String, mime: String) {
        val bytes = runCatching { context.assets.open(path).use { it.readBytes() } }.getOrNull()
        if (bytes == null) sendErr(out, 404, "Asset not found")
        else sendBytes(out, 200, mime, bytes)
    }

    private fun sendJson(out: OutputStream, code: Int, obj: JSONObject) =
        sendBytes(out, code, "application/json; charset=utf-8", obj.toString().toByteArray(Charsets.UTF_8))

    private fun sendJsonArray(out: OutputStream, code: Int, arr: JSONArray) =
        sendBytes(out, code, "application/json; charset=utf-8", arr.toString().toByteArray(Charsets.UTF_8))

    private fun sendErr(out: OutputStream, code: Int, msg: String) =
        sendJson(out, code, JSONObject().put("error", msg))

    private fun sendHtml(out: OutputStream, code: Int, html: String) =
        sendBytes(out, code, "text/html; charset=utf-8", html.toByteArray(Charsets.UTF_8))

    private fun sendEmpty(out: OutputStream, code: Int, reason: String) {
        out.write("HTTP/1.1 $code $reason\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".toByteArray())
    }

    private fun sendBytes(out: OutputStream, code: Int, mime: String, bytes: ByteArray) {
        val hdr = "HTTP/1.1 $code OK\r\nContent-Type: $mime\r\nContent-Length: ${bytes.size}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        out.write(hdr.toByteArray(Charsets.US_ASCII))
        out.write(bytes)
    }
}
