package com.amorikfm.app

import android.content.Context
import okhttp3.FormBody
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import org.schabi.newpipe.extractor.InfoItem
import org.schabi.newpipe.extractor.MediaFormat
import org.schabi.newpipe.extractor.NewPipe
import org.schabi.newpipe.extractor.ServiceList
import org.schabi.newpipe.extractor.StreamingService
import org.schabi.newpipe.extractor.stream.AudioStream
import org.schabi.newpipe.extractor.stream.StreamInfoItem
import org.schabi.newpipe.extractor.stream.VideoStream
import java.io.File
import java.io.RandomAccessFile
import java.net.URI
import java.net.URLEncoder
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

data class MediaItem(
    val platform: String,
    val sourceId: String,
    val sourceUrl: String?,
    val sourceTitle: String,
    val uploader: String,
    val title: String,
    val artist: String,
    val durationMs: Long,
    val thumbnail: String?,
    val spotifyId: String? = null,
    val viewCount: Long = 0L
) {
    fun toJson(): JSONObject = JSONObject()
        .put("platform", platform)
        .put("source_id", sourceId)
        .put("source_url", sourceUrl ?: JSONObject.NULL)
        .put("source_title", sourceTitle)
        .put("uploader", uploader)
        .put("title", title)
        .put("artist", artist)
        .put("duration_ms", durationMs)
        .put("thumbnail", thumbnail ?: JSONObject.NULL)
        .put("spotify_id", spotifyId ?: JSONObject.NULL)
        .put("view_count", viewCount)
        .put("description", "")
}

data class RemoteStreamInfo(
    val url: String,
    val mime: String,
    val headers: Map<String, String> = emptyMap(),
    val expiresAtMs: Long
)

sealed class StreamTarget {
    data class LocalFile(val file: File, val mime: String) : StreamTarget()
    data class Remote(val info: RemoteStreamInfo) : StreamTarget()
}

class AmorikMedia(
    private val context: Context,
    private val settings: SettingsStore,
    private val db: AmorikDb
) {
    private val http = OkHttpDownloader.getInstance().client
    private val streamCache = ConcurrentHashMap<String, RemoteStreamInfo>()
    private val trackLocks = ConcurrentHashMap<String, Any>()

    private fun lockFor(key: String): Any = trackLocks.computeIfAbsent(key) { Any() }

    fun sha16(text: String): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(text.toByteArray(Charsets.UTF_8))
        return digest.take(8).joinToString("") { "%02x".format(it) }
    }

    fun classifyUrl(rawUrl: String): String {
        val u = rawUrl.trim().lowercase()
        if (!u.startsWith("http://") && !u.startsWith("https://")) return "unknown"
        if ("open.spotify.com" in u) {
            return if ("/playlist/" in u || "/album/" in u || "/artist/" in u) "spotify_playlist" else "spotify_track"
        }
        if ("music.yandex." in u) {
            return when {
                "/playlist" in u -> "yandex_playlist"
                "/track/" in u -> "yandex_track"
                "/album/" in u -> "yandex_album"
                "/artist/" in u -> "yandex_artist"
                else -> "yandex_playlist"
            }
        }
        if ("youtube.com" in u || "youtu.be" in u || "music.youtube.com" in u) {
            val listVal = Regex("""[?&]list=([^&]+)""").find(u)?.groupValues?.get(1)
            val isPl = "/playlist" in u || (listVal != null && ("/watch" !in u || listVal.startsWith("pl") || listVal.startsWith("ol")))
            return if (isPl) "youtube_playlist" else "youtube"
        }
        if ("soundcloud.com" in u) {
            return if ("/sets/" in u) "soundcloud_playlist" else "soundcloud"
        }
        if ("bandcamp.com" in u) {
            return if ("/album/" in u) "bandcamp_playlist" else "bandcamp"
        }
        return "generic_url"
    }

    private fun servicePlatformKey(svc: StreamingService): String {
        val name = svc.serviceInfo.name.lowercase()
        return when {
            "soundcloud" in name -> "soundcloud"
            "bandcamp" in name -> "bandcamp"
            "youtube" in name -> "youtube"
            else -> "web"
        }
    }

    fun searchMedia(query: String, platform: String, page: Int, limit: Int): List<MediaItem> {
        val q = query.trim()
        if (q.isEmpty()) return emptyList()
        val platforms = when (platform.lowercase()) {
            "youtube" -> listOf("youtube")
            "soundcloud" -> listOf("soundcloud")
            else -> listOf("youtube", "soundcloud")
        }
        val perPlat = if (platforms.size > 1) (limit / 2).coerceAtLeast(4) else limit
        if (platforms.size == 1) {
            return searchPlatform(platforms[0], q, page, perPlat).take(limit)
        }
        val results = ConcurrentHashMap<String, List<MediaItem>>()
        val latch = CountDownLatch(platforms.size)
        val exec = Executors.newFixedThreadPool(platforms.size)
        for (plat in platforms) {
            exec.execute {
                try {
                    results[plat] = searchPlatform(plat, q, page, perPlat)
                } finally {
                    latch.countDown()
                }
            }
        }
        latch.await(20, TimeUnit.SECONDS)
        exec.shutdown()
        val combined = mutableListOf<MediaItem>()
        for (plat in platforms) {
            results[plat]?.let { combined.addAll(it) }
        }
        return combined.take(limit)
    }

    private fun searchPlatform(plat: String, q: String, page: Int, count: Int): List<MediaItem> {
        val svc = if (plat == "soundcloud") ServiceList.SoundCloud else ServiceList.YouTube
        return runCatching {
            val extractor = svc.getSearchExtractor(q)
            extractor.fetchPage()
            var infoPage = extractor.initialPage
            var cur = 1
            while (cur < page && infoPage.hasNextPage()) {
                infoPage = extractor.getPage(infoPage.nextPage)
                cur++
            }
            infoPage.items.filterIsInstance<StreamInfoItem>().take(count).map {
                fromStreamInfoItem(it, plat)
            }
        }.getOrElse { emptyList() }
    }

    fun resolveBestMatch(title: String, artist: String, expectedMs: Long): MediaItem? {
        val q = "$artist - $title".trim().trimStart('-').trim()
        if (q.isEmpty()) return null
        val candidates = searchMedia(q, "all", 1, 8)
        return candidates.maxByOrNull { scoreCandidate(it, title, artist, expectedMs) }
    }

    fun discoveryFeed(category: String, platform: String, page: Int, seeds: List<String>): List<MediaItem> {
        val queries = when (category) {
            "trends" -> listOf("top music hits 2026 official", "trending tracks electronic pop", "новинки музыки 2026")
            "rus" -> listOf("русский рок инди хиты", "новая русская музыка", "русский поп реп")
            "indie" -> listOf("indie rock alternative dream pop", "инди музыка", "bedroom pop indie")
            "phonk" -> listOf("phonk drift electronic synthwave", "hardwave dark club music", "фонк электроника")
            "anime" -> listOf("anime opening ost rock jpop", "attack on titan chainsw man ost", "jrock anime op")
            "lofi" -> listOf("lofi hip hop chill beats", "ambient chillwave study beats")
            else -> {
                if (seeds.isNotEmpty()) {
                    val idx = ((page - 1).coerceAtLeast(0)) % seeds.size
                    val artist = seeds[idx]
                    listOf("$artist official audio", "similar artists to $artist mix")
                } else {
                    listOf("top music 2026 official", "electronic indie hits")
                }
            }
        }
        val q = queries[((page - 1).coerceAtLeast(0)) % queries.size]
        val list = searchMedia(q, platform, ((page - 1) / queries.size) + 1, 12)
        return list
    }

    fun inspectUrl(rawUrl: String): JSONObject {
        val clean = rawUrl.trim()
        val kind = classifyUrl(clean)
        return when (kind) {
            "spotify_playlist", "spotify_track" -> scrapeSpotifyUrl(clean, kind == "spotify_playlist")
            "yandex_playlist", "yandex_track", "yandex_album", "yandex_artist" -> inspectYandexUrl(clean, kind)
            "youtube_playlist", "soundcloud_playlist", "bandcamp_playlist" -> {
                val svc = when {
                    kind.startsWith("soundcloud") -> ServiceList.SoundCloud
                    kind.startsWith("bandcamp") -> ServiceList.Bandcamp
                    else -> ServiceList.YouTube
                }
                extractPlaylistWithService(svc, clean)
            }
            "youtube", "soundcloud", "bandcamp" -> {
                val svc = when (kind) {
                    "soundcloud" -> ServiceList.SoundCloud
                    "bandcamp" -> ServiceList.Bandcamp
                    else -> ServiceList.YouTube
                }
                extractStreamWithService(svc, clean)
            }
            "generic_url" -> inspectGenericUrl(clean)
            else -> throw IllegalArgumentException("Укажите корректную ссылку (http:// или https://)")
        }
    }

    private fun extractPlaylistWithService(svc: StreamingService, clean: String): JSONObject {
        val plat = servicePlatformKey(svc)
        val pl = svc.getPlaylistExtractor(clean)
        pl.fetchPage()
        val items = JSONArray()
        var infoPage = pl.initialPage
        while (true) {
            infoPage.items.filterIsInstance<StreamInfoItem>().forEach {
                items.put(fromStreamInfoItem(it, plat).toJson())
            }
            if (!infoPage.hasNextPage() || items.length() >= 25000) break
            infoPage = pl.getPage(infoPage.nextPage)
        }
        return JSONObject()
            .put("kind", "playlist")
            .put("platform", plat)
            .put("title", pl.name ?: "Плейлист")
            .put("author", runCatching { pl.uploaderName }.getOrNull() ?: "Импорт")
            .put("cover_url", runCatching { pl.thumbnails.maxByOrNull { it.width }?.url }.getOrNull() ?: JSONObject.NULL)
            .put("items", items)
    }

    private fun extractStreamWithService(svc: StreamingService, clean: String): JSONObject {
        val plat = servicePlatformKey(svc)
        val ex = svc.getStreamExtractor(clean)
        ex.fetchPage()
        val thumb = runCatching { ex.thumbnails.maxByOrNull { it.width }?.url }.getOrNull()
        val (artist, title) = splitArtistTitle(ex.name ?: "Трек", ex.uploaderName ?: plat)
        val entry = MediaItem(
            platform = plat,
            sourceId = ex.id ?: sha16(clean),
            sourceUrl = ex.url ?: clean,
            sourceTitle = ex.name ?: title,
            uploader = ex.uploaderName ?: artist,
            title = title,
            artist = artist,
            durationMs = (ex.length.coerceAtLeast(0L)) * 1000L,
            thumbnail = thumb
        )
        return JSONObject()
            .put("kind", "track")
            .put("platform", plat)
            .put("title", title)
            .put("author", artist)
            .put("cover_url", thumb ?: JSONObject.NULL)
            .put("items", JSONArray().put(entry.toJson()))
    }

    private fun inspectGenericUrl(clean: String): JSONObject {
        val npSvc = runCatching { NewPipe.getServiceByUrl(clean) }.getOrNull()
        if (npSvc != null) {
            val linkType = runCatching { npSvc.getLinkTypeByUrl(clean) }.getOrNull()
            if (linkType == StreamingService.LinkType.PLAYLIST) {
                return extractPlaylistWithService(npSvc, clean)
            }
            if (linkType == StreamingService.LinkType.STREAM) {
                return extractStreamWithService(npSvc, clean)
            }
        }

        val uri = runCatching { URI(clean) }.getOrNull()
        val pathLow = (uri?.path ?: clean).lowercase()
        val directExt = listOf(".mp3", ".m4a", ".aac", ".ogg", ".opus", ".wav", ".flac").any { pathLow.endsWith(it) }
        if (directExt) {
            return buildDirectAudioInspect(clean, uri?.host ?: "Интернет", null, null)
        }

        val req = Request.Builder().url(clean).header("User-Agent", OkHttpDownloader.USER_AGENT).build()
        http.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) throw IllegalStateException("Страница недоступна (${resp.code})")
            val ct = (resp.header("Content-Type") ?: "").lowercase()
            if (ct.startsWith("audio/") || ct == "application/ogg") {
                return buildDirectAudioInspect(clean, uri?.host ?: "Интернет", null, null)
            }
            val html = resp.body?.string() ?: ""
            val ogAudio = Regex("""<meta[^>]+property=["']og:audio(?::url|:secure_url)?["'][^>]+content=["']([^"']+)["']""", RegexOption.IGNORE_CASE)
                .find(html)?.groupValues?.get(1)
                ?: Regex("""<(?:audio|source)[^>]+src=["']([^"']+)["']""", RegexOption.IGNORE_CASE)
                    .find(html)?.groupValues?.get(1)
            if (ogAudio.isNullOrBlank()) {
                throw IllegalArgumentException("По этой ссылке не найден поддерживаемый аудиопоток или плейлист")
            }
            val resolvedAudio = runCatching { URI(clean).resolve(ogAudio.trim()).toString() }.getOrDefault(ogAudio.trim())
            val ogTitle = Regex("""<meta[^>]+property=["']og:title["'][^>]+content=["']([^"']+)["']""", RegexOption.IGNORE_CASE)
                .find(html)?.groupValues?.get(1)
                ?: Regex("""<title[^>]*>(.*?)</title>""", setOf(RegexOption.IGNORE_CASE, RegexOption.DOT_MATCHES_ALL))
                    .find(html)?.groupValues?.get(1)
            val ogImg = Regex("""<meta[^>]+property=["']og:image["'][^>]+content=["']([^"']+)["']""", RegexOption.IGNORE_CASE)
                .find(html)?.groupValues?.get(1)
                ?.let { runCatching { URI(clean).resolve(it.trim()).toString() }.getOrNull() }
            return buildDirectAudioInspect(resolvedAudio, uri?.host ?: "Интернет", ogTitle, ogImg)
        }
    }

    private fun buildDirectAudioInspect(audioUrl: String, host: String, rawTitle: String?, coverUrl: String?): JSONObject {
        val guessedName = rawTitle?.trim()?.takeIf { it.isNotEmpty() }
            ?: runCatching {
                URI(audioUrl).path.substringAfterLast('/').substringBeforeLast('.').replace('_', ' ').replace('-', ' ').trim()
            }.getOrDefault("").ifBlank { host }
        val (artist, title) = splitArtistTitle(guessedName, host)
        val entry = MediaItem(
            platform = "web",
            sourceId = sha16(audioUrl),
            sourceUrl = audioUrl,
            sourceTitle = guessedName,
            uploader = host,
            title = title,
            artist = artist,
            durationMs = 0L,
            thumbnail = coverUrl
        )
        return JSONObject()
            .put("kind", "track")
            .put("platform", "web")
            .put("title", title)
            .put("author", artist)
            .put("cover_url", coverUrl ?: JSONObject.NULL)
            .put("items", JSONArray().put(entry.toJson()))
    }

    fun fetchSpotifyTrackThumb(trackId: String): String? {
        if (trackId.isBlank()) return null
        runCatching {
            val oe = "https://open.spotify.com/oembed?url=https://open.spotify.com/track/$trackId"
            val req = Request.Builder().url(oe).header("User-Agent", "AmorikFM/2.1.1").build()
            http.newCall(req).execute().use { resp ->
                if (resp.isSuccessful) {
                    val raw = resp.body?.string() ?: ""
                    val url = JSONObject(raw).optString("thumbnail_url", "").trim()
                    if (url.startsWith("http")) return url
                }
            }
        }
        runCatching {
            val url = "https://open.spotify.com/embed/track/$trackId"
            val req = Request.Builder().url(url).header("User-Agent", "AmorikFM/2.1.1").build()
            val html = http.newCall(req).execute().use { it.body?.string() ?: "" }
            val nextRegex = Regex("""<script[^>]*id="__NEXT_DATA__"[^>]*>(.*?)</script>""", RegexOption.DOT_MATCHES_ALL)
            val jsonRaw = nextRegex.find(html)?.groupValues?.get(1) ?: return@runCatching
            val ent = JSONObject(jsonRaw).optJSONObject("props")?.optJSONObject("pageProps")
                ?.optJSONObject("state")?.optJSONObject("data")?.optJSONObject("entity")
            val vis = ent?.optJSONObject("visualIdentity")?.optJSONArray("image")
            if (vis != null && vis.length() > 0) {
                val u = vis.getJSONObject(vis.length() - 1).optString("url", "").trim()
                if (u.startsWith("http")) return u
            }
        }
        return null
    }

    private fun scrapeSpotifyUrl(url: String, isPlaylist: Boolean): JSONObject {
        val embedUrl = url
            .replace("open.spotify.com/playlist/", "open.spotify.com/embed/playlist/")
            .replace("open.spotify.com/album/", "open.spotify.com/embed/album/")
            .replace("open.spotify.com/artist/", "open.spotify.com/embed/artist/")
            .replace("open.spotify.com/track/", "open.spotify.com/embed/track/")
            .substringBefore("?")
        val req = Request.Builder().url(embedUrl).header("User-Agent", "AmorikFM/2.1.4").build()
        val html = http.newCall(req).execute().use { it.body?.string() ?: "" }
        val nextRegex = Regex("""<script[^>]*id="__NEXT_DATA__"[^>]*>(.*?)</script>""", RegexOption.DOT_MATCHES_ALL)
        val jsonRaw = nextRegex.find(html)?.groupValues?.get(1)
            ?: throw IllegalStateException("Не удалось прочитать страницу Spotify")
        val root = JSONObject(jsonRaw)
        val settingsObj = root.optJSONObject("props")?.optJSONObject("pageProps")?.optJSONObject("state")?.optJSONObject("settings")
        val accessToken = settingsObj?.optJSONObject("session")?.optString("accessToken", "")?.trim().orEmpty()

        if (isPlaylist && "/playlist/" in url && accessToken.isNotEmpty()) {
            val plId = url.substringAfter("/playlist/").substringBefore("?").substringBefore("/")
            if (plId.isNotEmpty()) {
                val pf = runCatching { fetchSpotifyPlaylistPathfinder(plId, accessToken) }.getOrNull()
                if (pf != null && pf.optJSONArray("items")?.length() ?: 0 > 0) {
                    return pf
                }
            }
        }

        val entity = root.optJSONObject("props")?.optJSONObject("pageProps")?.optJSONObject("state")?.optJSONObject("data")?.optJSONObject("entity")
            ?: throw IllegalStateException("Плейлист или трек Spotify недоступен")

        val plTitle = entity.optString("name", entity.optString("title", "Плейлист Spotify"))
        val cover = entity.optJSONObject("visualIdentity")?.optJSONArray("image")?.let { arr ->
            if (arr.length() > 0) arr.getJSONObject(arr.length() - 1).optString("url").ifBlank { null } else null
        } ?: entity.optJSONObject("coverArt")?.optJSONArray("sources")?.let { arr ->
            if (arr.length() > 0) arr.getJSONObject(arr.length() - 1).optString("url").ifBlank { null } else null
        }

        val items = JSONArray()
        val list = entity.optJSONArray("trackList")
        if (list != null) {
            val thumbs = arrayOfNulls<String>(list.length())
            val spIds = (0 until list.length()).map { idx ->
                list.getJSONObject(idx).optString("uri", "").substringAfterLast(":").ifBlank { null }
            }
            if (list.length() in 1..50) {
                val exec = Executors.newFixedThreadPool(minOf(8, list.length()))
                val latch = CountDownLatch(list.length())
                for (i in 0 until list.length()) {
                    val spId = spIds[i]
                    exec.execute {
                        try {
                            if (!spId.isNullOrBlank()) {
                                thumbs[i] = fetchSpotifyTrackThumb(spId)
                            }
                        } finally {
                            latch.countDown()
                        }
                    }
                }
                latch.await(30, TimeUnit.SECONDS)
                exec.shutdown()
            }
            for (i in 0 until list.length()) {
                val t = list.getJSONObject(i)
                val title = t.optString("title", "Трек")
                val artist = t.optString("subtitle", "")
                val spId = spIds[i]
                val dur = t.optLong("duration", 0L)
                items.put(
                    MediaItem(
                        platform = "spotify_import",
                        sourceId = spId ?: "",
                        sourceUrl = null,
                        sourceTitle = title,
                        uploader = artist,
                        title = title,
                        artist = artist,
                        durationMs = dur,
                        thumbnail = thumbs[i],
                        spotifyId = spId
                    ).toJson()
                )
            }
        } else {
            val title = entity.optString("name", plTitle)
            val artists = entity.optJSONArray("artists")?.let { arr ->
                (0 until arr.length()).joinToString(", ") { arr.getJSONObject(it).optString("name") }
            } ?: ""
            val dur = entity.optLong("duration", 0L)
            val spId = url.substringAfterLast("/").substringBefore("?")
            items.put(
                MediaItem(
                    platform = "spotify_import",
                    sourceId = spId,
                    sourceUrl = null,
                    sourceTitle = title,
                    uploader = artists,
                    title = title,
                    artist = artists,
                    durationMs = dur,
                    thumbnail = cover,
                    spotifyId = spId
                ).toJson()
            )
        }

        if (isPlaylist && items.length() == 0) {
            throw IllegalStateException("Spotify не вернул список треков — проверьте доступность или вставьте список вручную")
        }

        return JSONObject()
            .put("kind", if (isPlaylist) "playlist" else "track")
            .put("platform", "spotify")
            .put("title", plTitle)
            .put("author", entity.optString("subtitle", "Spotify"))
            .put("cover_url", cover ?: JSONObject.NULL)
            .put("items", items)
    }

    private fun fetchSpotifyPathfinderPage(playlistId: String, token: String, offset: Int, limit: Int): JSONObject {
        val bodyJson = JSONObject()
            .put(
                "variables",
                JSONObject()
                    .put("uri", "spotify:playlist:$playlistId")
                    .put("offset", offset)
                    .put("limit", limit)
                    .put("enableWatchFeedEntrypoint", false)
            )
            .put("operationName", "fetchPlaylist")
            .put(
                "extensions",
                JSONObject().put(
                    "persistedQuery",
                    JSONObject().put("version", 1).put("sha256Hash", "7982b11e21535cd2594badc40030b745671b61a1fa66766e569d45e6364f3422")
                )
            )
        val req = Request.Builder()
            .url("https://api-partner.spotify.com/pathfinder/v2/query")
            .header("Authorization", "Bearer $token")
            .header("User-Agent", "AmorikFM/2.1.4")
            .post(bodyJson.toString().toRequestBody("application/json; charset=utf-8".toMediaType()))
            .build()
        val pfClient = http.newBuilder().readTimeout(60, TimeUnit.SECONDS).build()
        pfClient.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) throw IllegalStateException("Spotify Pathfinder HTTP ${resp.code}")
            return JSONObject(resp.body?.string() ?: "{}")
        }
    }

    private fun parsePathfinderItems(arr: JSONArray?): List<MediaItem> {
        if (arr == null) return emptyList()
        val out = mutableListOf<MediaItem>()
        for (i in 0 until arr.length()) {
            val it = arr.optJSONObject(i) ?: continue
            val data = it.optJSONObject("itemV2")?.optJSONObject("data")
            val uri = data?.optString("uri", "")?.ifBlank { null }
                ?: it.optJSONObject("itemV3")?.optJSONObject("data")?.optString("uri", "")
                ?: ""
            val tid = uri.substringAfterLast(":").ifBlank { "" }
            val title = data?.optString("name", "")?.ifBlank { null }
                ?: it.optJSONObject("itemV3")?.optJSONObject("data")?.optJSONObject("identityTrait")?.optString("name", "")
                ?: ""
            if (title.isBlank()) continue
            val artistsList = mutableListOf<String>()
            val aItems = data?.optJSONObject("artists")?.optJSONArray("items")
            if (aItems != null) {
                for (j in 0 until aItems.length()) {
                    val n = aItems.optJSONObject(j)?.optJSONObject("profile")?.optString("name", "")?.trim()
                    if (!n.isNullOrBlank()) artistsList.add(n)
                }
            }
            if (artistsList.isEmpty()) {
                val cItems = it.optJSONObject("itemV3")?.optJSONObject("data")?.optJSONObject("identityTrait")
                    ?.optJSONObject("contributors")?.optJSONArray("items")
                if (cItems != null) {
                    for (j in 0 until cItems.length()) {
                        val n = cItems.optJSONObject(j)?.optString("name", "")?.trim()
                        if (!n.isNullOrBlank()) artistsList.add(n)
                    }
                }
            }
            val artist = if (artistsList.isEmpty()) "Spotify" else artistsList.joinToString(", ")
            val durMs = data?.optJSONObject("trackDuration")?.optLong("totalMilliseconds", 0L)
                ?: it.optJSONObject("itemV3")?.optJSONObject("data")?.optJSONObject("consumptionExperienceTrait")
                    ?.optJSONObject("duration")?.optLong("seconds", 0L)?.times(1000L)
                ?: 0L
            val srcs = data?.optJSONObject("albumOfTrack")?.optJSONObject("coverArt")?.optJSONArray("sources")
            var thumb: String? = null
            if (srcs != null && srcs.length() > 0) {
                var bestW = -1
                for (j in 0 until srcs.length()) {
                    val s = srcs.optJSONObject(j) ?: continue
                    val w = s.optInt("width", 0)
                    val u = s.optString("url", "")
                    if (u.startsWith("http") && w >= bestW) {
                        bestW = w
                        thumb = u
                    }
                }
            }
            out.add(
                MediaItem(
                    platform = "spotify_import",
                    sourceId = tid,
                    sourceUrl = null,
                    sourceTitle = title,
                    uploader = artist,
                    title = title,
                    artist = artist,
                    durationMs = durMs,
                    thumbnail = thumb,
                    spotifyId = tid.ifBlank { null }
                )
            )
        }
        return out
    }

    private fun fetchSpotifyPlaylistPathfinder(playlistId: String, token: String): JSONObject {
        val pageSize = 1000
        val first = fetchSpotifyPathfinderPage(playlistId, token, 0, pageSize)
        val pv2 = first.optJSONObject("data")?.optJSONObject("playlistV2")
            ?: throw IllegalStateException("Spotify Pathfinder: empty playlistV2")
        val plTitle = pv2.optString("name", "Плейлист Spotify").ifBlank { "Плейлист Spotify" }
        val plAuthor = pv2.optJSONObject("ownerV2")?.optJSONObject("data")?.optString("name", "Spotify") ?: "Spotify"
        val coverUrl = pv2.optJSONObject("images")?.optJSONArray("items")?.optJSONObject(0)
            ?.optJSONArray("sources")?.let { srcs ->
                if (srcs.length() > 0) srcs.getJSONObject(srcs.length() - 1).optString("url").ifBlank { null } else null
            }
        val content = pv2.optJSONObject("content") ?: JSONObject()
        val total = content.optInt("totalCount", 0)
        val pages = ConcurrentHashMap<Int, List<MediaItem>>()
        pages[0] = parsePathfinderItems(content.optJSONArray("items"))

        if (total > pageSize) {
            val offsets = (pageSize until total step pageSize).toList()
            val exec = Executors.newFixedThreadPool(minOf(4, offsets.size))
            val latch = CountDownLatch(offsets.size)
            for (off in offsets) {
                exec.execute {
                    try {
                        val p = fetchSpotifyPathfinderPage(playlistId, token, off, pageSize)
                        val arr = p.optJSONObject("data")?.optJSONObject("playlistV2")?.optJSONObject("content")?.optJSONArray("items")
                        pages[off] = parsePathfinderItems(arr)
                    } catch (_: Throwable) {
                    } finally {
                        latch.countDown()
                    }
                }
            }
            latch.await(180, TimeUnit.SECONDS)
            exec.shutdown()
        }

        val items = JSONArray()
        for (off in pages.keys.sorted()) {
            pages[off]?.forEach { items.put(it.toJson()) }
        }
        return JSONObject()
            .put("kind", "playlist")
            .put("platform", "spotify_import")
            .put("title", plTitle)
            .put("author", plAuthor)
            .put("cover_url", coverUrl ?: JSONObject.NULL)
            .put("items", items)
    }

    private fun yandexCoverUrl(rawUri: String?, size: String): String? {
        val t = rawUri?.trim().orEmpty()
        if (t.isEmpty()) return null
        val withScheme = if (t.startsWith("http://") || t.startsWith("https://")) t else "https://${t.trimStart('/')}"
        return withScheme.replace("%%", size)
    }

    private fun yandexTrackToItem(t: JSONObject): MediaItem? {
        val baseTitle = t.optString("title", "").trim()
        if (baseTitle.isEmpty()) return null
        val ver = t.optString("version", "").trim()
        val title = if (ver.isNotEmpty() && !baseTitle.lowercase().contains(ver.lowercase())) "$baseTitle ($ver)" else baseTitle
        val arts = t.optJSONArray("artists")
        val aNames = mutableListOf<String>()
        if (arts != null) {
            for (i in 0 until arts.length()) {
                val n = arts.optJSONObject(i)?.optString("name", "")?.trim()
                if (!n.isNullOrBlank()) aNames.add(n)
            }
        }
        val artist = if (aNames.isEmpty()) "Неизвестный исполнитель" else aNames.joinToString(", ")
        val dur = t.optLong("durationMs", 0L)
        val idStr = t.optString("id", "").trim()
        val covUri = t.optString("coverUri", "").ifBlank { t.optString("ogImage", "") }
            .ifBlank { t.optJSONArray("albums")?.optJSONObject(0)?.optString("coverUri", "").orEmpty() }
        val thumb = yandexCoverUrl(covUri, "400x400")
        return MediaItem(
            platform = "yandex_import",
            sourceId = if (idStr.isNotEmpty()) "ym_$idStr" else "",
            sourceUrl = null,
            sourceTitle = title,
            uploader = artist,
            title = title,
            artist = artist,
            durationMs = dur,
            thumbnail = thumb
        )
    }

    private fun fetchYandexJson(url: String): JSONObject {
        val req = Request.Builder().url(url).header("User-Agent", "AmorikFM/2.1.4").header("Accept", "application/json").build()
        val ymClient = http.newBuilder().readTimeout(60, TimeUnit.SECONDS).build()
        ymClient.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) {
                throw IllegalStateException("Яндекс Музыка вернула ошибку (${resp.code}) — проверьте, что плейлист публичный")
            }
            return JSONObject(resp.body?.string() ?: "{}")
        }
    }

    private fun fetchYandexTracksBatch(ids: List<String>): Map<String, JSONObject> {
        val map = ConcurrentHashMap<String, JSONObject>()
        if (ids.isEmpty()) return map
        val chunks = ids.chunked(400)
        val exec = Executors.newFixedThreadPool(minOf(4, chunks.size))
        val latch = CountDownLatch(chunks.size)
        val ymClient = http.newBuilder().readTimeout(60, TimeUnit.SECONDS).build()
        for (chunk in chunks) {
            exec.execute {
                try {
                    val body = FormBody.Builder().add("track-ids", chunk.joinToString(",")).build()
                    val req = Request.Builder().url("https://api.music.yandex.net/tracks")
                        .header("User-Agent", "AmorikFM/2.1.4").post(body).build()
                    ymClient.newCall(req).execute().use { resp ->
                        if (resp.isSuccessful) {
                            val arr = JSONObject(resp.body?.string() ?: "{}").optJSONArray("result")
                            if (arr != null) {
                                for (i in 0 until arr.length()) {
                                    val t = arr.optJSONObject(i) ?: continue
                                    val tid = t.optString("id", "")
                                    if (tid.isNotEmpty()) map[tid] = t
                                }
                            }
                        }
                    }
                } catch (_: Throwable) {
                } finally {
                    latch.countDown()
                }
            }
        }
        latch.await(180, TimeUnit.SECONDS)
        exec.shutdown()
        return map
    }

    private fun inspectYandexUrl(rawUrl: String, kind: String): JSONObject {
        val uri = URI(rawUrl)
        val segs = (uri.path ?: "").split('/').filter { it.isNotEmpty() }
        when (kind) {
            "yandex_track" -> {
                val tid = segs.indexOf("track").takeIf { it >= 0 }?.let { segs.getOrNull(it + 1) }
                    ?: throw IllegalArgumentException("Не найден ID трека Яндекс Музыки")
                val arr = fetchYandexJson("https://api.music.yandex.net/tracks/$tid").optJSONArray("result")
                val entry = arr?.optJSONObject(0)?.let { yandexTrackToItem(it) }
                    ?: throw IllegalStateException("Трек Яндекс Музыки не найден")
                return JSONObject().put("kind", "track").put("platform", "yandex_import")
                    .put("title", entry.title).put("author", entry.artist)
                    .put("cover_url", entry.thumbnail ?: JSONObject.NULL)
                    .put("items", JSONArray().put(entry.toJson()))
            }
            "yandex_album" -> {
                val aid = segs.indexOf("album").takeIf { it >= 0 }?.let { segs.getOrNull(it + 1) }
                    ?: throw IllegalArgumentException("Не найден ID альбома Яндекс Музыки")
                val res = fetchYandexJson("https://api.music.yandex.net/albums/$aid/with-tracks").optJSONObject("result")
                    ?: throw IllegalStateException("Альбом Яндекс Музыки не найден")
                val title = res.optString("title", "Альбом Яндекс Музыки")
                val cov = yandexCoverUrl(res.optString("coverUri", "").ifBlank { res.optString("ogImage", "") }, "600x600")
                val items = JSONArray()
                val vols = res.optJSONArray("volumes")
                if (vols != null) {
                    for (vi in 0 until vols.length()) {
                        val trs = vols.optJSONArray(vi) ?: continue
                        for (ti in 0 until trs.length()) {
                            trs.optJSONObject(ti)?.let { yandexTrackToItem(it)?.let { mi -> items.put(mi.toJson()) } }
                        }
                    }
                }
                return JSONObject().put("kind", "playlist").put("platform", "yandex_import")
                    .put("title", title).put("author", "Яндекс Музыка")
                    .put("cover_url", cov ?: JSONObject.NULL).put("items", items)
            }
            "yandex_artist" -> {
                val artId = segs.indexOf("artist").takeIf { it >= 0 }?.let { segs.getOrNull(it + 1) }
                    ?: throw IllegalArgumentException("Не найден ID исполнителя Яндекс Музыки")
                val brief = runCatching { fetchYandexJson("https://api.music.yandex.net/artists/$artId/brief-info") }.getOrNull()
                val artObj = brief?.optJSONObject("result")?.optJSONObject("artist")
                val artName = artObj?.optString("name", "Исполнитель")?.ifBlank { "Исполнитель" } ?: "Исполнитель"
                val cov = yandexCoverUrl(artObj?.optJSONObject("cover")?.optString("uri", ""), "600x600")
                val items = JSONArray()
                var page = 0
                while (true) {
                    val pJson = fetchYandexJson("https://api.music.yandex.net/artists/$artId/tracks?page=$page&page-size=200").optJSONObject("result")
                        ?: break
                    val arr = pJson.optJSONArray("tracks") ?: break
                    for (i in 0 until arr.length()) {
                        arr.optJSONObject(i)?.let { yandexTrackToItem(it)?.let { mi -> items.put(mi.toJson()) } }
                    }
                    val total = pJson.optJSONObject("pager")?.optInt("total", 0) ?: 0
                    if (arr.length() == 0 || items.length() >= total || items.length() >= 25000) break
                    page++
                }
                return JSONObject().put("kind", "playlist").put("platform", "yandex_import")
                    .put("title", artName).put("author", artName)
                    .put("cover_url", cov ?: JSONObject.NULL).put("items", items)
            }
            else -> {
                val uIdx = segs.indexOf("users")
                val pIdx = segs.indexOfFirst { it == "playlists" || it == "playlist" }
                val apiUrl = if (uIdx >= 0 && pIdx > uIdx && segs.size > pIdx + 1) {
                    "https://api.music.yandex.net/users/${segs[uIdx + 1]}/playlists/${segs[pIdx + 1]}"
                } else if (pIdx >= 0 && segs.size > pIdx + 1) {
                    "https://api.music.yandex.net/playlist/${segs[pIdx + 1]}"
                } else {
                    throw IllegalArgumentException("Некорректная ссылка Яндекс Музыки")
                }
                val root = runCatching { fetchYandexJson(apiUrl) }.getOrElse { firstErr ->
                    val htmlReq = Request.Builder().url(rawUrl).header("User-Agent", OkHttpDownloader.USER_AGENT).build()
                    val resolved = http.newCall(htmlReq).execute().use { r ->
                        val body = r.body?.string() ?: ""
                        val mUuid = Regex(""""playlistUuid"\s*:\s*"([^"]+)"""").find(body)?.groupValues?.get(1)
                        if (!mUuid.isNullOrBlank() && !mUuid.startsWith("lk.")) "https://api.music.yandex.net/playlist/$mUuid" else null
                    } ?: throw firstErr
                    fetchYandexJson(resolved)
                }
                val res = root.optJSONObject("result")
                    ?: throw IllegalStateException("Плейлист Яндекс Музыки не найден или закрыт")
                val plTitle = res.optString("title", "Плейлист Яндекс Музыки")
                val plAuthor = res.optJSONObject("owner")?.let { it.optString("name").ifBlank { it.optString("login") } } ?: "Яндекс Музыка"
                val covUri = res.optJSONObject("cover")?.optString("uri", "").orEmpty()
                    .ifBlank { res.optString("ogImage", "") }
                    .ifBlank { res.optJSONObject("cover")?.optJSONArray("itemsUri")?.optString(0, "").orEmpty() }
                val cov = yandexCoverUrl(covUri, "600x600")
                val rawTracks = res.optJSONArray("tracks") ?: JSONArray()
                val missing = mutableListOf<String>()
                for (i in 0 until rawTracks.length()) {
                    val obj = rawTracks.optJSONObject(i) ?: continue
                    val inner = obj.optJSONObject("track")
                    if (inner == null || !inner.has("title")) {
                        val tid = obj.optString("id", "")
                        if (tid.isNotEmpty()) missing.add(tid)
                    }
                }
                val fetchedMap = if (missing.isNotEmpty()) fetchYandexTracksBatch(missing) else emptyMap()
                val items = JSONArray()
                for (i in 0 until rawTracks.length()) {
                    val obj = rawTracks.optJSONObject(i) ?: continue
                    val inner = obj.optJSONObject("track")?.takeIf { it.has("title") }
                        ?: obj.optString("id", "").let { fetchedMap[it] }
                    if (inner != null) {
                        yandexTrackToItem(inner)?.let { items.put(it.toJson()) }
                    }
                }
                if (items.length() == 0) throw IllegalStateException("Плейлист Яндекс Музыки пуст")
                return JSONObject().put("kind", "playlist").put("platform", "yandex_import")
                    .put("title", plTitle).put("author", plAuthor)
                    .put("cover_url", cov ?: JSONObject.NULL).put("items", items)
            }
        }
    }

    private fun fromStreamInfoItem(item: StreamInfoItem, plat: String): MediaItem {
        val rawTitle = item.name ?: "Трек"
        val uploader = item.uploaderName ?: plat
        val (artist, title) = splitArtistTitle(rawTitle, uploader)
        val thumb = item.thumbnails.maxByOrNull { it.width }?.url
        return MediaItem(
            platform = plat,
            sourceId = sha16(item.url ?: rawTitle),
            sourceUrl = item.url,
            sourceTitle = rawTitle,
            uploader = uploader,
            title = title,
            artist = artist,
            durationMs = (item.duration.coerceAtLeast(0L)) * 1000L,
            thumbnail = thumb,
            viewCount = item.viewCount.coerceAtLeast(0L)
        )
    }

    private fun splitArtistTitle(rawTitle: String, uploader: String): Pair<String, String> {
        val clean = rawTitle
            .replace(Regex("""\[(.*?official.*?|.*?audio.*?|.*?lyrics.*?)\]""", RegexOption.IGNORE_CASE), "")
            .replace(Regex("""\((.*?official.*?|.*?audio.*?|.*?video.*?)\)""", RegexOption.IGNORE_CASE), "")
            .trim()
        val seps = listOf(" — ", " - ", " – ")
        for (sep in seps) {
            val idx = clean.indexOf(sep)
            if (idx > 1) {
                return clean.substring(0, idx).trim() to clean.substring(idx + sep.length).trim()
            }
        }
        val cleanUploader = uploader.replace(" - Topic", "", true).trim().ifEmpty { "Исполнитель" }
        return cleanUploader to clean
    }

    fun resolveTrackAudioStream(trackId: Long, autoDownload: Boolean, dataSaver: Boolean): StreamTarget {
        val track = db.getTrack(trackId) ?: throw IllegalStateException("Трек не найден")
        val af = if (track.isNull("audio_file")) null else track.optString("audio_file", "")
        if (!af.isNullOrBlank()) {
            val f = File(settings.audioDir, af)
            if (f.isFile && f.length() > 1024) {
                val mime = if (track.isNull("audio_mime")) mimeForFile(f) else track.optString("audio_mime", mimeForFile(f))
                return StreamTarget.LocalFile(f, mime)
            }
        }
        if (autoDownload) {
            val cached = cacheTrackAudio(trackId)
            val newAf = cached.optString("audio_file", "")
            val f = File(settings.audioDir, newAf)
            return StreamTarget.LocalFile(f, cached.optString("audio_mime", mimeForFile(f)))
        }

        val resolvedUrl = ensureTrackSourceUrl(track)
        val plat = db.getTrack(trackId)?.optString("source_type", "youtube") ?: "youtube"
        val cacheKey = "aud:${trackId}:${if (dataSaver) "ds" else "hq"}"
        streamCache[cacheKey]?.let {
            if (it.expiresAtMs > System.currentTimeMillis() + 60_000L) return StreamTarget.Remote(it)
        }

        val info = extractBestAudioRemote(resolvedUrl, plat, dataSaver)
        streamCache[cacheKey] = info
        return StreamTarget.Remote(info)
    }

    private fun ensureTrackSourceUrl(track: JSONObject): String {
        val existing = if (track.isNull("source_url")) "" else track.optString("source_url", "")
        if (existing.startsWith("http")) return existing

        val tid = track.getLong("id")
        val title = track.optString("title", "")
        val artist = track.optString("artist", "")
        val expectedDur = track.optLong("duration_ms", 0L)
        val best = resolveBestMatch(title, artist, expectedDur)
            ?: throw IllegalStateException("Источник трека не найден")
        val srcUrl = best.sourceUrl ?: throw IllegalStateException("Пустой URL источника")
        var covFile: String? = null
        if (track.isNull("cover_file") && !settings.load().optBoolean("data_saver", false) && !best.thumbnail.isNullOrBlank()) {
            covFile = downloadCoverHashed(best.thumbnail)
        }
        db.updateTrackMedia(
            tid,
            sourceUrl = srcUrl,
            sourceId = best.sourceId,
            sourceTitle = best.sourceTitle,
            coverFile = covFile
        )
        if (!best.thumbnail.isNullOrBlank()) db.updateTrackCover(tid, covFile, best.thumbnail)
        db.setTrackSourceType(tid, best.platform)
        return srcUrl
    }

    fun resolveExternalAudioStream(url: String, dataSaver: Boolean): StreamTarget {
        val key = "extaud:${sha16(url)}:${if (dataSaver) "ds" else "hq"}"
        streamCache[key]?.let {
            if (it.expiresAtMs > System.currentTimeMillis() + 60_000L) return StreamTarget.Remote(it)
        }
        val low = url.lowercase()
        val plat = when {
            "soundcloud.com" in low -> "soundcloud"
            "bandcamp.com" in low -> "bandcamp"
            "youtube.com" in low || "youtu.be" in low -> "youtube"
            else -> "web"
        }
        val info = extractBestAudioRemote(url, plat, dataSaver)
        streamCache[key] = info
        return StreamTarget.Remote(info)
    }

    fun getExternalVideoInfo(url: String, force: Boolean, dataSaver: Boolean): JSONObject {
        val empty = JSONObject()
            .put("has_video", false)
            .put("is_full_video", false)
            .put("is_video_cached", false)
            .put("video_url", JSONObject.NULL)
            .put("width", 0)
            .put("height", 0)
        if (dataSaver || url.isBlank()) return empty
        val isYt = "youtube.com" in url.lowercase() || "youtu.be" in url.lowercase()
        if (!isYt && !force) return empty

        val ex = ServiceList.YouTube.getStreamExtractor(url)
        ex.fetchPage()
        val candidates: List<VideoStream> = ((ex.videoStreams ?: emptyList()) + (ex.videoOnlyStreams ?: emptyList()))
            .filter { it.format == MediaFormat.MPEG_4 }
            .ifEmpty { (ex.videoStreams ?: emptyList()) + (ex.videoOnlyStreams ?: emptyList()) }
        val best = pickCompactVideoStream(candidates)
            ?: return empty

        val h = parseHeight(best.resolution).coerceAtLeast(240)
        val hasClip = !url.contains("music.youtube.com", true)
        streamCache["extvid:${sha16(url)}"] = RemoteStreamInfo(
            url = best.content,
            mime = if (best.format == MediaFormat.WEBM) "video/webm" else "video/mp4",
            headers = mapOf("User-Agent" to OkHttpDownloader.USER_AGENT),
            expiresAtMs = System.currentTimeMillis() + 15 * 60_000L
        )
        return JSONObject()
            .put("has_video", true)
            .put("is_full_video", hasClip || force)
            .put("is_video_cached", false)
            .put("video_url", "/api/media/video-external?url=${URLEncoder.encode(url, "UTF-8")}")
            .put("width", (h * 16) / 9)
            .put("height", h)
    }

    fun resolveExternalVideoStream(url: String): StreamTarget {
        val key = "extvid:${sha16(url)}"
        streamCache[key]?.let {
            if (it.expiresAtMs > System.currentTimeMillis() + 60_000L) return StreamTarget.Remote(it)
        }
        getExternalVideoInfo(url, true, false)
        val fresh = streamCache[key] ?: throw IllegalStateException("Видео недоступно")
        return StreamTarget.Remote(fresh)
    }

    private fun scoreCandidate(c: MediaItem, wantTitle: String, wantArtist: String, expectedMs: Long): Double {
        var score = 0.0
        val hay = "${c.artist} ${c.title} ${c.sourceTitle}".lowercase()
        val wTitle = wantTitle.lowercase()
        val wArtist = wantArtist.lowercase()
        if (wTitle.isNotEmpty() && wTitle in hay) score += 25.0
        if (wArtist.isNotEmpty() && wArtist in hay) score += 20.0
        if (expectedMs > 0 && c.durationMs > 0) {
            val diffSec = kotlin.math.abs(expectedMs - c.durationMs) / 1000.0
            score += (20.0 - diffSec).coerceAtLeast(-20.0)
        }
        val penalties = listOf("slowed", "reverb", "nightcore", "sped up", "8d", "karaoke", "cover", "remix", "минус")
        for (p in penalties) {
            if (p in hay && p !in wTitle) score -= 18.0
        }
        return score
    }

    private fun extractBestAudioRemote(sourceUrl: String, platform: String, dataSaver: Boolean): RemoteStreamInfo {
        val pathLow = runCatching { URI(sourceUrl).path.lowercase() }.getOrDefault(sourceUrl.lowercase())
        val directMime = when {
            pathLow.endsWith(".mp3") -> "audio/mpeg"
            pathLow.endsWith(".m4a") || pathLow.endsWith(".aac") -> "audio/mp4"
            pathLow.endsWith(".ogg") || pathLow.endsWith(".opus") -> "audio/ogg"
            pathLow.endsWith(".wav") -> "audio/wav"
            pathLow.endsWith(".flac") -> "audio/flac"
            platform == "web" -> "audio/mpeg"
            else -> null
        }
        if (directMime != null) {
            return RemoteStreamInfo(
                url = sourceUrl,
                mime = directMime,
                headers = mapOf("User-Agent" to OkHttpDownloader.USER_AGENT),
                expiresAtMs = System.currentTimeMillis() + 2 * 60 * 60_000L
            )
        }
        val svc = runCatching { NewPipe.getServiceByUrl(sourceUrl) }.getOrNull() ?: when {
            platform == "soundcloud" || "soundcloud.com" in sourceUrl -> ServiceList.SoundCloud
            platform == "bandcamp" || "bandcamp.com" in sourceUrl -> ServiceList.Bandcamp
            else -> ServiceList.YouTube
        }
        val ex = svc.getStreamExtractor(sourceUrl)
        ex.fetchPage()
        val audioStreams: List<AudioStream> = ex.audioStreams ?: emptyList()
        if (audioStreams.isEmpty()) throw IllegalStateException("Аудиопоток не найден")

        val compatible = audioStreams.filter { it.format == MediaFormat.M4A || it.format == MediaFormat.WEBMA_OPUS || it.format == MediaFormat.MP3 }
            .ifEmpty { audioStreams }

        val picked = if (dataSaver) {
            compatible.minByOrNull { it.averageBitrate.takeIf { b -> b > 0 } ?: 128 }
        } else {
            compatible.maxByOrNull {
                (if (it.format == MediaFormat.M4A) 20 else 0) + (it.averageBitrate.coerceAtLeast(64))
            }
        } ?: compatible.first()

        val mime = when (picked.format) {
            MediaFormat.M4A -> "audio/mp4"
            MediaFormat.MP3 -> "audio/mpeg"
            MediaFormat.WEBMA_OPUS, MediaFormat.WEBMA -> "audio/webm"
            else -> "audio/mp4"
        }
        return RemoteStreamInfo(
            url = picked.content,
            mime = mime,
            headers = mapOf("User-Agent" to OkHttpDownloader.USER_AGENT),
            expiresAtMs = System.currentTimeMillis() + 15 * 60_000L
        )
    }

    fun cacheTrackAudio(trackId: Long): JSONObject {
        synchronized(lockFor("aud:$trackId")) {
            val cur = db.getTrack(trackId) ?: throw IllegalStateException("Трек не найден")
            val af = if (cur.isNull("audio_file")) null else cur.optString("audio_file", "")
            if (!af.isNullOrBlank() && File(settings.audioDir, af).isFile) return cur

            val srcUrl = ensureTrackSourceUrl(cur)
            val ds = settings.load().optBoolean("data_saver", false)
            val refreshed = db.getTrack(trackId) ?: cur
            val srcType = refreshed.optString("source_type", "youtube")
            return try {
                downloadAndSaveAudio(trackId, refreshed, srcUrl, srcType, ds)
            } catch (firstErr: Throwable) {
                val title = refreshed.optString("title", "")
                val artist = refreshed.optString("artist", "")
                val q = "$artist - $title".trim().trimStart('-').trim()
                val alt = searchMedia(q, "youtube", 1, 6)
                    .filter { !it.sourceUrl.isNullOrBlank() && it.sourceUrl != srcUrl }
                    .maxByOrNull { scoreCandidate(it, title, artist, refreshed.optLong("duration_ms", 0L)) }
                    ?: throw firstErr
                val altUrl = alt.sourceUrl ?: throw firstErr
                val covFile = if (refreshed.isNull("cover_file") && !ds && !alt.thumbnail.isNullOrBlank()) {
                    downloadCoverHashed(alt.thumbnail)
                } else {
                    null
                }
                db.updateTrackMedia(
                    trackId,
                    sourceUrl = altUrl,
                    sourceId = alt.sourceId,
                    sourceTitle = alt.sourceTitle,
                    coverFile = covFile
                )
                db.setTrackSourceType(trackId, alt.platform)
                downloadAndSaveAudio(trackId, db.getTrack(trackId) ?: refreshed, altUrl, alt.platform, ds)
            }
        }
    }

    private fun downloadAndSaveAudio(
        trackId: Long,
        cur: JSONObject,
        srcUrl: String,
        srcType: String,
        ds: Boolean
    ): JSONObject {
        val remote = extractBestAudioRemote(srcUrl, srcType, ds)
        val ext = when {
            "webm" in remote.mime -> "webm"
            "mpeg" in remote.mime -> "mp3"
            else -> "m4a"
        }
        val fname = "tr_$trackId.$ext"
        val dest = File(settings.audioDir, fname)
        downloadStreamToFile(remote, dest)
        return db.updateTrackMedia(trackId, audioFile = fname, audioMime = remote.mime) ?: cur
    }

    fun getTrackVideoInfo(trackId: Long, force: Boolean, dataSaver: Boolean): JSONObject {
        val track = db.getTrack(trackId) ?: throw IllegalStateException("Трек не найден")
        val vf = if (track.isNull("video_file")) null else track.optString("video_file", "")
        if (!vf.isNullOrBlank() && File(settings.videoDir, vf).isFile) {
            return JSONObject()
                .put("has_video", true)
                .put("is_full_video", true)
                .put("is_video_cached", true)
                .put("video_url", "/api/tracks/$trackId/video")
                .put("width", 1280)
                .put("height", 720)
        }
        if (dataSaver) {
            return JSONObject()
                .put("has_video", false)
                .put("is_full_video", false)
                .put("is_video_cached", false)
                .put("video_url", JSONObject.NULL)
                .put("width", 0)
                .put("height", 0)
        }

        val plat = track.optString("source_type", "")
        val srcUrl = if (track.isNull("source_url")) "" else track.optString("source_url", "")
        if (plat != "youtube" && !force) {
            return JSONObject().put("has_video", false).put("is_full_video", false).put("is_video_cached", false).put("video_url", JSONObject.NULL)
        }
        val url = srcUrl.ifEmpty { ensureTrackSourceUrl(track) }
        val ex = ServiceList.YouTube.getStreamExtractor(url)
        ex.fetchPage()

        val candidates: List<VideoStream> = ((ex.videoStreams ?: emptyList()) + (ex.videoOnlyStreams ?: emptyList()))
            .filter { it.format == MediaFormat.MPEG_4 }
            .ifEmpty { (ex.videoStreams ?: emptyList()) + (ex.videoOnlyStreams ?: emptyList()) }

        val best = pickCompactVideoStream(candidates)
            ?: return JSONObject().put("has_video", false).put("is_full_video", false).put("is_video_cached", false).put("video_url", JSONObject.NULL)

        val h = parseHeight(best.resolution).coerceAtLeast(240)
        val hasClip = track.isNull("video_has_clip").let {
            if (!it) track.optBoolean("has_video", true) else !track.optString("source_url").contains("music.youtube.com")
        }
        db.updateTrackMedia(trackId, videoHasClip = true)
        streamCache["vid:$trackId"] = RemoteStreamInfo(
            url = best.content,
            mime = if (best.format == MediaFormat.WEBM) "video/webm" else "video/mp4",
            headers = mapOf("User-Agent" to OkHttpDownloader.USER_AGENT),
            expiresAtMs = System.currentTimeMillis() + 15 * 60_000L
        )
        return JSONObject()
            .put("has_video", true)
            .put("is_full_video", hasClip || force)
            .put("is_video_cached", false)
            .put("video_url", "/api/tracks/$trackId/video")
            .put("width", (h * 16) / 9)
            .put("height", h)
    }

    fun resolveTrackVideoStream(trackId: Long): StreamTarget {
        val track = db.getTrack(trackId) ?: throw IllegalStateException("Трек не найден")
        val vf = if (track.isNull("video_file")) null else track.optString("video_file", "")
        if (!vf.isNullOrBlank()) {
            val f = File(settings.videoDir, vf)
            if (f.isFile && f.length() > 1024) return StreamTarget.LocalFile(f, mimeForFile(f))
        }
        streamCache["vid:$trackId"]?.let {
            if (it.expiresAtMs > System.currentTimeMillis() + 60_000L) return StreamTarget.Remote(it)
        }
        getTrackVideoInfo(trackId, true, false)
        val fresh = streamCache["vid:$trackId"] ?: throw IllegalStateException("Видео недоступно")
        return StreamTarget.Remote(fresh)
    }

    fun cacheTrackVideo(trackId: Long): JSONObject {
        synchronized(lockFor("vid:$trackId")) {
            val cur = db.getTrack(trackId) ?: throw IllegalStateException("Трек не найден")
            val vf = if (cur.isNull("video_file")) null else cur.optString("video_file", "")
            if (!vf.isNullOrBlank() && File(settings.videoDir, vf).isFile) return cur
            val target = resolveTrackVideoStream(trackId)
            if (target is StreamTarget.Remote) {
                val fname = "vid_$trackId.mp4"
                val dest = File(settings.videoDir, fname)
                downloadStreamToFile(target.info, dest)
                return db.updateTrackMedia(trackId, videoFile = fname, videoHasClip = true) ?: cur
            }
            return cur
        }
    }

    fun downloadCoverHashed(url: String?): String? {
        val clean = url?.trim()
        if (clean.isNullOrBlank() || !clean.startsWith("http")) return null
        return downloadCoverImage(clean, "cov_${sha16(clean)}")
    }

    fun downloadCoverImage(url: String?, stem: String): String? {
        if (url.isNullOrBlank() || !url.startsWith("http")) return null
        val fname = "$stem.jpg"
        val dest = File(settings.coversDir, fname)
        if (dest.isFile && dest.length() >= 256) return fname
        return runCatching {
            val req = Request.Builder().url(url).header("User-Agent", OkHttpDownloader.USER_AGENT).build()
            http.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) return null
                val bytes = resp.body?.bytes() ?: return null
                if (bytes.size < 256) return null
                dest.writeBytes(bytes)
                fname
            }
        }.getOrNull()
    }

    fun invalidateAudioCache(trackId: Long?, extUrl: String?, dataSaver: Boolean) {
        if (trackId != null) streamCache.remove("aud:$trackId:${if (dataSaver) "ds" else "hq"}")
        if (!extUrl.isNullOrBlank()) streamCache.remove("extaud:${sha16(extUrl)}:${if (dataSaver) "ds" else "hq"}")
    }

    fun invalidateVideoCache(trackId: Long?, extUrl: String?) {
        if (trackId != null) streamCache.remove("vid:$trackId")
        if (!extUrl.isNullOrBlank()) streamCache.remove("extvid:${sha16(extUrl)}")
    }

    fun repairLegacyCoversIfNeeded(): Int {
        val curSettings = settings.load()
        if (curSettings.optBoolean("cover_repair_v21", false)) return 0
        val tracks = db.listTracks(false, "")
        val countByCover = HashMap<String, Int>()
        for (i in 0 until tracks.length()) {
            val cu = tracks.getJSONObject(i).optString("cover_url", "")
            if (cu.isNotBlank() && cu != "null") {
                countByCover[cu] = (countByCover[cu] ?: 0) + 1
            }
        }
        val toRepair = mutableListOf<JSONObject>()
        for (i in 0 until tracks.length()) {
            val tr = tracks.getJSONObject(i)
            val spId = if (tr.isNull("spotify_id")) "" else tr.optString("spotify_id", "")
            val covUrl = if (tr.isNull("cover_url")) "" else tr.optString("cover_url", "")
            val remoteCov = if (tr.isNull("cover_remote_url")) "" else tr.optString("cover_remote_url", "")
            val isLegacyTr = covUrl.contains("/api/covers/tr_")
            val isShared = covUrl.isNotBlank() && (countByCover[covUrl] ?: 0) >= 3
            val missing = covUrl.isBlank() || !covUrl.startsWith("/api/covers/")
            if ((spId.isNotBlank() && (missing || isLegacyTr || isShared)) || (isLegacyTr && remoteCov.startsWith("http"))) {
                toRepair.add(tr)
            }
        }
        var repaired = 0
        if (toRepair.isNotEmpty()) {
            val exec = Executors.newFixedThreadPool(minOf(6, toRepair.size))
            val latch = CountDownLatch(toRepair.size)
            for (tr in toRepair) {
                exec.execute {
                    try {
                        val tid = tr.getLong("id")
                        val spId = if (tr.isNull("spotify_id")) "" else tr.optString("spotify_id", "")
                        val artist = tr.optString("artist", "")
                        val title = tr.optString("title", "")
                        val dur = tr.optLong("duration_ms", 0L)
                        var url: String? = null
                        if (spId.isNotBlank()) {
                            url = fetchSpotifyTrackThumb(spId)
                        }
                        if (url.isNullOrBlank()) {
                            val remote = if (tr.isNull("cover_remote_url")) "" else tr.optString("cover_remote_url", "")
                            if (remote.startsWith("http") && !tr.optString("cover_url", "").contains("/api/covers/tr_")) {
                                url = remote
                            } else {
                                url = resolveBestMatch(title, artist, dur)?.thumbnail
                                if (url.isNullOrBlank() && remote.startsWith("http")) url = remote
                            }
                        }
                        if (!url.isNullOrBlank()) {
                            val saved = downloadCoverHashed(url)
                            if (saved != null) {
                                db.updateTrackCover(tid, saved, url)
                                synchronized(this) { repaired++ }
                            }
                        }
                    } catch (_: Throwable) {
                    } finally {
                        latch.countDown()
                    }
                }
            }
            latch.await(90, TimeUnit.SECONDS)
            exec.shutdown()
        }
        settings.update(JSONObject().put("cover_repair_v21", true))
        return repaired
    }

    fun ensurePreviewAudio(url: String): Pair<File, String> {
        val fname = "prev_${sha16(url)}.m4a"
        val dest = File(settings.previewDir, fname)
        if (dest.isFile && dest.length() > 2048) return dest to "audio/mp4"
        val remote = extractBestAudioRemote(url, if ("soundcloud" in url) "soundcloud" else "youtube", true)
        downloadStreamToFile(remote, dest)
        return dest to remote.mime
    }

    fun parseImportText(text: String): List<Triple<String, String, Long>> {
        val lines = text.lines().map { it.trim() }.filter { it.isNotEmpty() }
        if (lines.isEmpty()) return emptyList()
        if ("track name" in lines[0].lowercase() && "artist" in lines[0].lowercase()) {
            val cols = parseCsvRow(lines[0]).map { it.lowercase() }
            val ti = cols.indexOfFirst { "track name" in it }
            val ai = cols.indexOfFirst { "artist name" in it }
            val di = cols.indexOfFirst { "duration" in it }
            if (ti >= 0) {
                return lines.drop(1).mapNotNull { row ->
                    val cells = parseCsvRow(row)
                    val title = cells.getOrNull(ti)?.trim().orEmpty()
                    val artist = if (ai >= 0) cells.getOrNull(ai)?.trim().orEmpty() else ""
                    val dur = if (di >= 0) cells.getOrNull(di)?.toLongOrNull() ?: 0L else 0L
                    if (title.isEmpty()) null else Triple(artist, title, dur)
                }
            }
        }
        return lines.mapNotNull { line ->
            val cleaned = line.replace(Regex("""^\d+[.)]\s*"""), "").trim()
            if (cleaned.startsWith("http")) return@mapNotNull null
            val sep = if (" — " in cleaned) " — " else if (" - " in cleaned) " - " else null
            if (sep != null) {
                val (a, t) = cleaned.split(sep, limit = 2)
                Triple(a.trim(), t.trim(), 0L)
            } else {
                Triple("", cleaned, 0L)
            }
        }
    }

    private fun parseCsvRow(line: String): List<String> {
        val out = mutableListOf<String>()
        val cur = StringBuilder()
        var inQ = false
        var i = 0
        while (i < line.length) {
            val ch = line[i]
            when {
                ch == '"' -> {
                    if (inQ && i + 1 < line.length && line[i + 1] == '"') {
                        cur.append('"'); i++
                    } else inQ = !inQ
                }
                ch == ',' && !inQ -> { out.add(cur.toString().trim()); cur.clear() }
                else -> cur.append(ch)
            }
            i++
        }
        out.add(cur.toString().trim())
        return out
    }

    private fun pickCompactVideoStream(candidates: List<VideoStream>): VideoStream? {
        if (candidates.isEmpty()) return null
        val compact = candidates
            .filter { parseHeight(it.resolution) in 144..360 }
            .maxByOrNull { parseHeight(it.resolution) + (if (!it.isVideoOnly) 500 else 0) }
        if (compact != null) return compact

        val mid = candidates
            .filter { parseHeight(it.resolution) in 144..480 }
            .minByOrNull { parseHeight(it.resolution) }
        return mid ?: candidates.minByOrNull { parseHeight(it.resolution).let { h -> if (h > 0) h else 9999 } }
    }

    private fun parseHeight(res: String?): Int =
        Regex("""(\d+)""").find(res ?: "")?.groupValues?.get(1)?.toIntOrNull() ?: 0

    private fun downloadStreamToFile(info: RemoteStreamInfo, dest: File) {
        val tmp = File(dest.parentFile, "${dest.name}.part")
        tmp.delete()

        val headReq = Request.Builder().url(info.url).head().apply {
            info.headers.forEach { (k, v) -> header(k, v) }
        }.build()
        val meta = runCatching {
            http.newCall(headReq).execute().use { resp ->
                if (!resp.isSuccessful) null
                else {
                    val len = resp.header("Content-Length")?.toLongOrNull() ?: 0L
                    val acceptRanges = resp.header("Accept-Ranges")?.lowercase()?.contains("bytes") == true
                    if (len > 524_288L && acceptRanges) len else null
                }
            }
        }.getOrNull()

        if (meta != null) {
            val ok = runCatching {
                downloadParallelChunks(info, tmp, meta, 4)
                true
            }.getOrDefault(false)
            if (ok && tmp.isFile && tmp.length() == meta) {
                dest.delete()
                if (!tmp.renameTo(dest)) {
                    tmp.copyTo(dest, overwrite = true)
                    tmp.delete()
                }
                return
            }
            tmp.delete()
        }

        val req = Request.Builder().url(info.url).apply {
            info.headers.forEach { (k, v) -> header(k, v) }
        }.build()
        http.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) throw IllegalStateException("HTTP ${resp.code}")
            resp.body?.byteStream()?.use { inp ->
                tmp.outputStream().buffered(65536).use { out ->
                    val buf = ByteArray(65536)
                    while (true) {
                        val n = inp.read(buf)
                        if (n <= 0) break
                        out.write(buf, 0, n)
                    }
                }
            } ?: throw IllegalStateException("Пустой поток")
        }
        dest.delete()
        if (!tmp.renameTo(dest)) {
            tmp.copyTo(dest, overwrite = true)
            tmp.delete()
        }
    }

    private fun downloadParallelChunks(info: RemoteStreamInfo, tmp: File, total: Long, chunks: Int) {
        RandomAccessFile(tmp, "rw").use { it.setLength(total) }
        val step = (total + chunks - 1) / chunks
        val ranges = mutableListOf<Pair<Long, Long>>()
        var pos = 0L
        while (pos < total) {
            val end = minOf(total - 1, pos + step - 1)
            ranges.add(pos to end)
            pos = end + 1
        }
        val exec = Executors.newFixedThreadPool(ranges.size)
        val latch = CountDownLatch(ranges.size)
        val errRef = AtomicReference<Throwable?>(null)
        for ((start, end) in ranges) {
            exec.execute {
                try {
                    val req = Request.Builder().url(info.url).apply {
                        info.headers.forEach { (k, v) -> header(k, v) }
                        header("Range", "bytes=$start-$end")
                    }.build()
                    http.newCall(req).execute().use { resp ->
                        if (resp.code != 206 && resp.code != 200) {
                            throw IllegalStateException("HTTP ${resp.code}")
                        }
                        val body = resp.body?.byteStream() ?: throw IllegalStateException("Empty chunk")
                        RandomAccessFile(tmp, "rw").use { raf ->
                            raf.seek(start)
                            val buf = ByteArray(65536)
                            var written = 0L
                            val expected = end - start + 1
                            while (written < expected) {
                                val n = body.read(buf)
                                if (n <= 0) break
                                val toWrite = minOf(n.toLong(), expected - written).toInt()
                                raf.write(buf, 0, toWrite)
                                written += toWrite
                            }
                            if (written != expected) throw IllegalStateException("Short chunk")
                        }
                    }
                } catch (t: Throwable) {
                    errRef.compareAndSet(null, t)
                } finally {
                    latch.countDown()
                }
            }
        }
        latch.await(120, TimeUnit.SECONDS)
        exec.shutdown()
        errRef.get()?.let { throw it }
    }

    fun mimeForFile(f: File): String = when (f.extension.lowercase()) {
        "mp3" -> "audio/mpeg"
        "webm" -> "audio/webm"
        "ogg", "opus" -> "audio/ogg"
        "wav" -> "audio/wav"
        "flac" -> "audio/flac"
        "mp4" -> "video/mp4"
        "png" -> "image/png"
        "webp" -> "image/webp"
        "jpg", "jpeg" -> "image/jpeg"
        "js" -> "application/javascript; charset=utf-8"
        "css" -> "text/css; charset=utf-8"
        "html" -> "text/html; charset=utf-8"
        "svg" -> "image/svg+xml"
        "webmanifest", "json" -> "application/json; charset=utf-8"
        else -> "audio/mp4"
    }
}
