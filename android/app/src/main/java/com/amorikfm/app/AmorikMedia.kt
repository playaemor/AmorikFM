package com.amorikfm.app

import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import com.antonkarpenko.ffmpegkit.FFmpegKit
import com.antonkarpenko.ffmpegkit.ReturnCode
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
import org.schabi.newpipe.extractor.stream.DeliveryMethod
import org.schabi.newpipe.extractor.stream.StreamInfoItem
import org.schabi.newpipe.extractor.stream.StreamType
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
    val viewCount: Long = 0L,
    val isLive: Boolean = false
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
        .put("is_live", isLive)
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
    private val streamHttp = OkHttpDownloader.getInstance().streamClient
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
        if ("music.apple.com" in u || "itunes.apple.com" in u) {
            if ("/album/" in u || "i=" in u || "itunes.apple.com" in u) return "apple_album"
        }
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
            return reorderSearchResults(searchPlatform(platforms[0], q, page, perPlat), q).take(limit)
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
        return reorderSearchResults(combined, q).take(limit)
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
        val ytCands = searchMedia(q, "youtube", 1, 8).filter { !it.isLive }
        var best: MediaItem? = ytCands.maxByOrNull { scoreCandidate(it, title, artist, expectedMs) }
        var bestScore = best?.let { scoreCandidate(it, title, artist, expectedMs) } ?: -9999.0

        val expText = "$artist $title"
        val strongStudio = best != null &&
            unwantedVariantPenalty("${best.title} ${best.sourceTitle}", expText) <= 0.0 &&
            (expectedMs <= 0L || (best.durationMs > 0L && kotlin.math.abs(best.durationMs - expectedMs) <= 8_000L)) &&
            bestScore >= 100.0
        if (strongStudio) return best

        val extraCands = java.util.Collections.synchronizedList(mutableListOf<MediaItem>())
        val latch = CountDownLatch(2)
        val exec = Executors.newFixedThreadPool(2)
        exec.execute {
            try { extraCands.addAll(searchMedia("$artist $title official audio".trim(), "youtube", 1, 6)) }
            finally { latch.countDown() }
        }
        exec.execute {
            try { extraCands.addAll(searchMedia("$artist $title".trim(), "soundcloud", 1, 6)) }
            finally { latch.countDown() }
        }
        latch.await(20, TimeUnit.SECONDS)
        exec.shutdown()

        for (cand in extraCands) {
            if (cand.isLive) continue
            val s = scoreCandidate(cand, title, artist, expectedMs)
            if (s > bestScore) {
                bestScore = s
                best = cand
            }
        }
        return best
    }

    fun discoveryFeed(category: String, platform: String, page: Int, seeds: List<String>): List<MediaItem> {
        val pIdx = (page - 1).coerceAtLeast(0)
        val queries = when (category) {
            "trends" -> listOf("top music hits 2026 official", "trending tracks electronic pop", "новинки музыки 2026")
            "new_releases" -> listOf("new music release 2026 official", "fresh hits 2026 official audio", "новинки музыки 2026 официальный звук")
            "rus" -> listOf("новая русская музыка 2026", "русский рок инди хиты", "русский поп реп")
            "rus_rap" -> listOf("русский рэп новинки 2026", "русский хип хоп official audio", "miyagi скриптoнит atl")
            "hiphop" -> listOf("hip hop trap hits official audio", "rap beats melodic rap 2026", "boom bap chill rap")
            "rock" -> listOf("alternative rock hits official", "modern rock band official audio", "русский рок классика новинки")
            "metal" -> listOf("metalcore melodic metal official", "heavy metal nu metal hits", "symphonic metal official audio")
            "indie" -> listOf("indie rock alternative dream pop", "sadsvit молчат дома инди", "bedroom pop indie")
            "pop" -> listOf("pop hits 2026 official audio", "synth pop dance pop hits", "инди поп хиты")
            "electronic" -> listOf("electronic edm future bass official", "melodic techno deep house", "drum and bass liquid")
            "phonk" -> listOf("phonk drift electronic synthwave", "hardwave dark club music", "brazilian phonk wave")
            "rnb" -> listOf("rnb soul vibes official audio", "neo soul smooth rnb", "alternative rnb 2026")
            "jazz" -> listOf("modern jazz nu jazz funk", "smooth saxophone jazz instrumental", "acid jazz soul groove")
            "anime" -> listOf("anime opening ost rock jpop", "video game soundtrack epic ost", "jrock anime op")
            "lofi" -> listOf("lofi hip hop chill beats", "ambient chillwave study beats")
            else -> {
                if (seeds.isNotEmpty()) {
                    val artist = seeds[pIdx % seeds.size]
                    listOf("$artist official audio", "similar artists to $artist mix", "$artist best songs")
                } else {
                    listOf("top music 2026 official", "electronic indie hits")
                }
            }
        }
        val q = queries[pIdx % queries.size]
        val list = searchMedia(q, platform, (pIdx / queries.size) + 1, 12)
        return list.filter { !it.isLive }
    }

    fun searchAlbums(query: String, page: Int, limit: Int): JSONArray {
        val clean = query.trim()
        if (clean.isEmpty()) return JSONArray()
        val p = page.coerceAtLeast(1)
        val lim = limit.coerceIn(4, 24)
        val enc = URLEncoder.encode(clean, "UTF-8")
        val yaUrl = "https://api.music.yandex.net/search?text=$enc&type=album&page=${p - 1}&pageSize=$lim"
        val itUrl = "https://itunes.apple.com/search?term=$enc&entity=album&limit=$lim&offset=${(p - 1) * lim}&country=RU"

        val merged = JSONArray()
        val seen = HashSet<String>()
        var yaRoot: JSONObject? = null
        var itRoot: JSONObject? = null
        val latch = CountDownLatch(2)
        val exec = Executors.newFixedThreadPool(2)
        exec.execute {
            try { yaRoot = runCatching { fetchYandexJson(yaUrl) }.getOrNull() } finally { latch.countDown() }
        }
        exec.execute {
            try {
                itRoot = runCatching {
                    val req = Request.Builder().url(itUrl).header("User-Agent", "AmorikFM/2.2.0").build()
                    http.newCall(req).execute().use { r -> if (r.isSuccessful) JSONObject(r.body?.string() ?: "{}") else null }
                }.getOrNull()
            } finally { latch.countDown() }
        }
        latch.await(15, TimeUnit.SECONDS)
        exec.shutdown()

        val yaArr = yaRoot?.optJSONObject("result")?.optJSONObject("albums")?.optJSONArray("results")
        if (yaArr != null) {
            for (i in 0 until yaArr.length()) {
                val a = yaArr.optJSONObject(i) ?: continue
                val idRaw = a.optString("id", "").trim()
                val id = if (idRaw.isNotEmpty()) idRaw else (a.optLong("id", 0L).takeIf { it > 0 }?.toString() ?: continue)
                val title = a.optString("title", "").trim()
                if (title.isEmpty()) continue
                val artist = a.optJSONArray("artists")?.let { arr ->
                    (0 until arr.length()).mapNotNull { arr.optJSONObject(it)?.optString("name")?.trim()?.takeIf { n -> n.isNotEmpty() } }.joinToString(", ")
                }?.ifEmpty { null } ?: "Неизвестный исполнитель"
                val year = a.optInt("year", 0).takeIf { it > 1900 }?.toString()
                val cov = yandexCoverUrl(a.optString("coverUri", "").ifBlank { a.optString("ogImage", "") }, "600x600")
                val trackCount = a.optInt("trackCount", 0)
                val k = "${artist.lowercase()}|${title.lowercase()}"
                if (seen.add(k)) {
                    merged.put(
                        JSONObject()
                            .put("id", id)
                            .put("platform", "yandex")
                            .put("title", title)
                            .put("artist", artist)
                            .put("year", year ?: JSONObject.NULL)
                            .put("track_count", trackCount)
                            .put("cover_url", cov ?: JSONObject.NULL)
                            .put("url", "https://music.yandex.ru/album/$id")
                    )
                }
            }
        }

        val itArr = itRoot?.optJSONArray("results")
        if (itArr != null) {
            for (i in 0 until itArr.length()) {
                val a = itArr.optJSONObject(i) ?: continue
                val cid = a.optLong("collectionId", 0L).takeIf { it > 0 }?.toString() ?: continue
                val title = a.optString("collectionName", "").trim()
                if (title.isEmpty()) continue
                val artist = a.optString("artistName", "").trim()
                if (artist.isEmpty()) continue
                val year = a.optString("releaseDate", "").take(4).takeIf { it.length == 4 && it.all { ch -> ch.isDigit() } }
                val cov = a.optString("artworkUrl100", "").takeIf { it.startsWith("http") }?.replace("100x100bb", "600x600bb")
                val trackCount = a.optInt("trackCount", 0)
                val url = a.optString("collectionViewUrl", "").ifBlank { "https://music.apple.com/album/$cid" }
                val k = "${artist.lowercase()}|${title.lowercase()}"
                if (seen.add(k)) {
                    merged.put(
                        JSONObject()
                            .put("id", cid)
                            .put("platform", "apple")
                            .put("title", title)
                            .put("artist", artist)
                            .put("year", year ?: JSONObject.NULL)
                            .put("track_count", trackCount)
                            .put("cover_url", cov ?: JSONObject.NULL)
                            .put("url", url)
                    )
                }
            }
        }
        return merged
    }

    private fun inspectAppleAlbum(rawUrl: String): JSONObject {
        val m = Regex("""(?:/id|\bid=|/album/(?:[^/]+/)?)(\d{5,15})""").find(rawUrl)
            ?: throw IllegalArgumentException("Не найден ID альбома Apple Music")
        val albumId = m.groupValues[1]
        var root: JSONObject? = null
        for (country in listOf("RU", "US")) {
            val apiUrl = "https://itunes.apple.com/lookup?id=$albumId&entity=song&country=$country&limit=200"
            val req = Request.Builder().url(apiUrl).header("User-Agent", "AmorikFM/2.2.0").build()
            val candidate = runCatching {
                http.newCall(req).execute().use { r -> if (r.isSuccessful) JSONObject(r.body?.string() ?: "{}") else null }
            }.getOrNull()
            if ((candidate?.optJSONArray("results")?.length() ?: 0) > 1) {
                root = candidate
                break
            }
        }
        val resArr = root?.optJSONArray("results") ?: throw IllegalStateException("Альбом не найден в каталоге")
        var albumTitle = "Альбом"
        var albumArtist = "Исполнитель"
        var coverUrl: String? = null
        var releaseYear: String? = null
        val items = JSONArray()
        for (i in 0 until resArr.length()) {
            val r = resArr.optJSONObject(i) ?: continue
            when (r.optString("wrapperType")) {
                "collection" -> {
                    albumTitle = r.optString("collectionName", albumTitle).ifBlank { albumTitle }
                    albumArtist = r.optString("artistName", albumArtist).ifBlank { albumArtist }
                    coverUrl = r.optString("artworkUrl100", "").takeIf { it.startsWith("http") }?.replace("100x100bb", "600x600bb")
                    releaseYear = r.optString("releaseDate", "").take(4).takeIf { it.length == 4 && it.all { ch -> ch.isDigit() } }
                }
                "track" -> {
                    val title = r.optString("trackName", "").trim()
                    if (title.isEmpty()) continue
                    val artist = r.optString("artistName", albumArtist).trim().ifEmpty { albumArtist }
                    val dur = r.optLong("trackTimeMillis", 0L)
                    val thumb = r.optString("artworkUrl100", "").takeIf { it.startsWith("http") }?.replace("100x100bb", "600x600bb") ?: coverUrl
                    val tid = r.optLong("trackId", 0L).takeIf { it > 0 }?.toString() ?: ""
                    items.put(
                        MediaItem(
                            platform = "spotify_import",
                            sourceId = tid,
                            sourceUrl = null,
                            sourceTitle = title,
                            uploader = artist,
                            title = title,
                            artist = artist,
                            durationMs = dur,
                            thumbnail = thumb
                        ).toJson()
                    )
                }
            }
        }
        if (items.length() == 0) throw IllegalStateException("В альбоме нет доступных треков")
        return JSONObject()
            .put("kind", "album")
            .put("platform", "apple")
            .put("title", albumTitle)
            .put("author", albumArtist)
            .put("release_year", releaseYear ?: JSONObject.NULL)
            .put("cover_url", coverUrl ?: JSONObject.NULL)
            .put("items", items)
    }

    fun playlistRecommendations(
        seeds: List<Pair<String, String>>,
        existingKeys: Set<String>,
        existingUrls: Set<String>,
        offset: Int,
        limit: Int
    ): JSONArray {
        val artists = mutableListOf<String>()
        val seenArt = HashSet<String>()
        for ((art, _) in seeds) {
            val clean = art.trim()
            if (clean.isNotEmpty() && clean != "Неизвестный исполнитель" && seenArt.add(clean.lowercase())) {
                artists.add(clean)
            }
        }
        val queries = if (artists.isNotEmpty()) {
            val n = artists.size
            val q1 = "${artists[offset % n]} official audio"
            if (n > 1) listOf(q1, "${artists[(offset + 1) % n]} mix music") else listOf(q1)
        } else {
            listOf("top trending music hits official")
        }
        val merged = mutableListOf<MediaItem>()
        for (q in queries) {
            runCatching { merged.addAll(searchMedia(q, "all", (offset / 3) + 1, 8)) }
        }
        val out = JSONArray()
        val seen = HashSet<String>()
        for (item in merged) {
            if (item.isLive) continue
            val tk = "${item.artist.trim().lowercase()}|${item.title.trim().lowercase()}"
            if (tk in existingKeys) continue
            if (!item.sourceUrl.isNullOrBlank() && item.sourceUrl in existingUrls) continue
            val uniq = "${item.platform}:${item.sourceId}"
            if (seen.add(uniq)) {
                out.put(item.toJson())
                if (out.length() >= limit) break
            }
        }
        return out
    }

    fun inspectUrl(rawUrl: String): JSONObject {
        val clean = rawUrl.trim()
        val kind = classifyUrl(clean)
        return when (kind) {
            "apple_album" -> inspectAppleAlbum(clean)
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
        val isYtAlbum = "youtube.com" in clean.lowercase() && "olak5uy_" in clean.lowercase()
        return JSONObject()
            .put("kind", if (isYtAlbum) "album" else "playlist")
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
        val req = Request.Builder().url(embedUrl).header("User-Agent", "AmorikFM/2.2.0").build()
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

        val isSpAlbum = isPlaylist && "/album/" in url.lowercase()
        val spYear = entity.optJSONObject("releaseDate")?.optString("isoString", "")?.take(4)
            ?.takeIf { it.length == 4 && it.all { ch -> ch.isDigit() } }
        return JSONObject()
            .put("kind", if (isSpAlbum) "album" else if (isPlaylist) "playlist" else "track")
            .put("platform", "spotify")
            .put("title", plTitle)
            .put("author", entity.optString("subtitle", "Spotify"))
            .put("release_year", spYear ?: JSONObject.NULL)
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
            .header("User-Agent", "AmorikFM/2.2.0")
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
        val req = Request.Builder().url(url).header("User-Agent", "AmorikFM/2.2.0").header("Accept", "application/json").build()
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
                        .header("User-Agent", "AmorikFM/2.2.0").post(body).build()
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
                val relYear = res.optInt("year", 0).takeIf { it > 1900 }?.toString()
                val artNames = res.optJSONArray("artists")?.let { arr ->
                    (0 until arr.length()).mapNotNull { arr.optJSONObject(it)?.optString("name")?.trim()?.takeIf { n -> n.isNotEmpty() } }.joinToString(", ")
                }?.ifEmpty { null } ?: "Яндекс Музыка"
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
                return JSONObject().put("kind", "album").put("platform", "yandex_import")
                    .put("title", title).put("author", artNames)
                    .put("release_year", relYear ?: JSONObject.NULL)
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
        val titleLow = rawTitle.lowercase()
        val urlLow = (item.url ?: "").lowercase()
        val liveBroadcastWords = listOf(
            "прямой эфир", "прямая трансляция", "трансляция", "livestream", "live stream", "24/7", "radio live", "в эфире"
        )
        val isLive = item.streamType == StreamType.LIVE_STREAM ||
            item.streamType == StreamType.AUDIO_LIVE_STREAM ||
            "/live/" in urlLow ||
            (plat == "youtube" && item.duration <= 0L) ||
            liveBroadcastWords.any { it in titleLow }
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
            viewCount = item.viewCount.coerceAtLeast(0L),
            isLive = isLive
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

    fun resolveTrackAudioStream(
        trackId: Long,
        autoDownload: Boolean,
        dataSaver: Boolean,
        forceRecover: Boolean = false
    ): StreamTarget {
        val track = db.getTrack(trackId) ?: throw IllegalStateException("Трек не найден")
        val af = if (track.isNull("audio_file")) null else track.optString("audio_file", "")
        if (!forceRecover && !af.isNullOrBlank()) {
            val f = File(settings.audioDir, af)
            if (f.isFile && f.length() > 1024) {
                val mime = if (track.isNull("audio_mime")) mimeForFile(f) else track.optString("audio_mime", mimeForFile(f))
                return StreamTarget.LocalFile(f, mime)
            }
        }
        if (autoDownload && !forceRecover) {
            val cached = cacheTrackAudio(trackId)
            val newAf = cached.optString("audio_file", "")
            val f = File(settings.audioDir, newAf)
            return StreamTarget.LocalFile(f, cached.optString("audio_mime", mimeForFile(f)))
        }

        val resolvedUrl = if (forceRecover) "" else runCatching { ensureTrackSourceUrl(track) }.getOrDefault("")
        val plat = db.getTrack(trackId)?.optString("source_type", "youtube") ?: "youtube"
        val cacheKey = "aud:${trackId}:${if (dataSaver) "ds" else "hq"}"
        if (!forceRecover) {
            streamCache[cacheKey]?.let {
                if (it.expiresAtMs > System.currentTimeMillis() + 60_000L) return StreamTarget.Remote(it)
            }
        }

        val firstRes = if (isStreamableUrl(resolvedUrl)) {
            runCatching { extractAudioTarget(resolvedUrl, plat, dataSaver) }
        } else {
            Result.failure(IllegalStateException("Пустой источник"))
        }
        val target = firstRes.getOrElse { firstErr ->
            val bad = if (resolvedUrl.startsWith("http")) resolvedUrl else track.optString("source_url", "")
            resolveWorkingCandidateFallback(trackId, track, bad.ifBlank { null }, dataSaver)
                ?: throw firstErr
        }
        if (target is StreamTarget.Remote) {
            streamCache[cacheKey] = target.info
        }
        return target
    }

    private fun collectFallbackCandidates(title: String, artist: String, expectedDurMs: Long, badUrl: String?): List<MediaItem> {
        val baseQ = "$artist - $title".trim().trimStart('-').trim()
        val altQ = "$artist $title audio".trim()
        val scQ = "$artist $title".trim()
        val ytRes = java.util.Collections.synchronizedList(mutableListOf<MediaItem>())
        val scRes = java.util.Collections.synchronizedList(mutableListOf<MediaItem>())
        val latch = CountDownLatch(3)
        val exec = Executors.newFixedThreadPool(3)
        exec.execute { try { ytRes.addAll(searchMedia(baseQ, "youtube", 1, 5)) } finally { latch.countDown() } }
        exec.execute { try { ytRes.addAll(searchMedia(altQ, "youtube", 1, 4)) } finally { latch.countDown() } }
        exec.execute { try { scRes.addAll(searchMedia(scQ, "soundcloud", 1, 4)) } finally { latch.countDown() } }
        latch.await(20, TimeUnit.SECONDS)
        exec.shutdown()

        val seen = HashSet<String>()
        if (!badUrl.isNullOrBlank()) seen.add(badUrl)
        val ytCands = mutableListOf<MediaItem>()
        for (item in ytRes) {
            if (item.isLive) continue
            val u = item.sourceUrl
            if (!u.isNullOrBlank() && seen.add(u)) ytCands.add(item)
        }
        val scCands = mutableListOf<MediaItem>()
        for (item in scRes) {
            if (item.isLive) continue
            val u = item.sourceUrl
            if (!u.isNullOrBlank() && seen.add(u)) scCands.add(item)
        }
        ytCands.sortByDescending { scoreCandidate(it, title, artist, expectedDurMs) }
        scCands.sortByDescending { scoreCandidate(it, title, artist, expectedDurMs) }

        val badWasYt = !badUrl.isNullOrBlank() && ("youtube" in badUrl.lowercase() || "youtu.be" in badUrl.lowercase())
        val out = mutableListOf<MediaItem>()
        val maxN = maxOf(ytCands.size, scCands.size)
        for (i in 0 until maxN) {
            if (badWasYt) {
                scCands.getOrNull(i)?.let { out.add(it) }
                ytCands.getOrNull(i)?.let { out.add(it) }
            } else {
                ytCands.getOrNull(i)?.let { out.add(it) }
                scCands.getOrNull(i)?.let { out.add(it) }
            }
        }
        return out
    }

    private fun resolveWorkingCandidateFallback(
        trackId: Long,
        track: JSONObject,
        badUrl: String?,
        dataSaver: Boolean
    ): StreamTarget? {
        val title = track.optString("title", "")
        val artist = track.optString("artist", "")
        val expectedDur = track.optLong("duration_ms", 0L)
        val candidates = collectFallbackCandidates(title, artist, expectedDur, badUrl)
        for (alt in candidates.take(6)) {
            val altUrl = alt.sourceUrl ?: continue
            val extracted = runCatching { extractAudioTarget(altUrl, alt.platform, dataSaver) }.getOrNull()
                ?: continue
            val covFile = if (track.isNull("cover_file") && !dataSaver && !alt.thumbnail.isNullOrBlank()) {
                downloadCoverHashed(alt.thumbnail)
            } else {
                null
            }
            if (alt.platform != "youtube") {
                val vf = File(settings.videoDir, "vid_tr_$trackId.mp4")
                if (vf.isFile) vf.delete()
            }
            db.updateTrackMedia(
                trackId,
                sourceUrl = altUrl,
                sourceId = alt.sourceId,
                sourceTitle = alt.sourceTitle,
                coverFile = covFile,
                clearVideo = (alt.platform != "youtube")
            )
            if (!alt.thumbnail.isNullOrBlank()) db.updateTrackCover(trackId, covFile, alt.thumbnail)
            db.setTrackSourceType(trackId, alt.platform)
            return extracted
        }
        return null
    }

    private fun isStreamableUrl(url: String?): Boolean {
        val clean = url?.trim().orEmpty()
        if (!clean.startsWith("http")) return false
        val low = clean.lowercase()
        return "music.yandex." !in low && "open.spotify." !in low
    }

    private fun ensureTrackSourceUrl(track: JSONObject): String {
        val existing = if (track.isNull("source_url")) "" else track.optString("source_url", "")
        if (isStreamableUrl(existing)) return existing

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

    fun resolveExternalAudioStream(
        url: String,
        dataSaver: Boolean,
        title: String = "",
        artist: String = "",
        forceRecover: Boolean = false
    ): StreamTarget {
        val key = "extaud:${sha16(url)}:${if (dataSaver) "ds" else "hq"}"
        if (!forceRecover) {
            streamCache[key]?.let {
                if (it.expiresAtMs > System.currentTimeMillis() + 60_000L) return StreamTarget.Remote(it)
            }
        }
        val low = url.lowercase()
        val plat = when {
            "soundcloud.com" in low -> "soundcloud"
            "bandcamp.com" in low -> "bandcamp"
            "youtube.com" in low || "youtu.be" in low -> "youtube"
            else -> "web"
        }
        val target = if (!forceRecover && isStreamableUrl(url)) {
            runCatching { extractAudioTarget(url, plat, dataSaver) }.getOrNull()
        } else {
            null
        } ?: run {
            val fallbackTitle = title.ifBlank {
                runCatching {
                    URI(url).path.trim('/').split('/').lastOrNull()
                        ?.replace('-', ' ')
                        ?.replace('_', ' ')
                        ?.trim()
                        .orEmpty()
                }.getOrDefault("")
            }
            if (fallbackTitle.isNotBlank() || artist.isNotBlank()) {
                val candidates = collectFallbackCandidates(fallbackTitle, artist, 0L, url)
                var chosen: StreamTarget? = null
                for (cand in candidates.take(6)) {
                    val u = cand.sourceUrl ?: continue
                    val res = runCatching { extractAudioTarget(u, cand.platform, dataSaver) }.getOrNull()
                    if (res != null) {
                        chosen = res
                        break
                    }
                }
                chosen
            } else {
                null
            }
        } ?: extractAudioTarget(url, plat, dataSaver)
        if (target is StreamTarget.Remote) streamCache[key] = target.info
        return target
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
            headers = streamHeadersForUrl(best.content),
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

    private fun unwantedVariantPenalty(candTitleRaw: String, expectedRaw: String): Double {
        val candLow = candTitleRaw.lowercase()
        val expLow = expectedRaw.lowercase()
        val tokenRe = Regex("[0-9a-zа-яё]+")
        val candTokens = tokenRe.findAll(candLow).map { it.value }.toSet()
        val expTokens = tokenRe.findAll(expLow).map { it.value }.toSet()

        val phrases = listOf(
            "sped up", "speed up", "1 hour", "10 hours", "bass boosted",
            "live at", "live @", "live from", "live session", "live performance", "live version",
            "live lounge", "bbc radio", "tiny desk", "colors show", "без слов", "без голоса",
            "no vocals", "without vocals", "off vocal", "backing track", "type beat",
            "живой звук", "живое выступление", "прямой эфир", "прямая трансляция",
            "live stream", "24/7", "cover by", "кавер на", "vocal cover", "guitar cover",
            "drum cover", "piano cover", "bass cover", "russian cover", "русский кавер",
            "на русском", "на пианино", "на гитаре", "in the style of", "made famous by",
            "ai cover", "ai version", "ai версия", "piano version", "guitar version", "music box"
        )
        val words = listOf(
            "slowed", "reverb", "nightcore", "8d", "pitched", "karaoke", "reaction", "loop",
            "cover", "tribute", "parody", "remix", "mashup", "bootleg", "live", "livestream",
            "stream", "acoustic", "instrumental", "piano", "guitar", "orchestral", "chiptune",
            "lullaby", "tutorial", "chords", "tabs", "teaser", "trailer", "fanmade",
            "minus", "минус", "минусовка", "караоке", "реакция",
            "кавер", "перепевка", "пародия", "трибьют", "ремикс", "мэшап",
            "лайв", "концерт", "concert", "выступление", "festival", "фестиваль",
            "tour", "квартирник", "unplugged", "session", "трансляция", "эфир", "стрим",
            "радио", "инструментал", "инструментальная", "акустика", "acapella", "акапелла",
            "акапела", "разбор", "аккорды", "табы", "тизер", "трейлер", "нейросеть"
        )
        var penalty = 0.0
        for (p in phrases) {
            if (p in candLow && p !in expLow) penalty += 145.0
        }
        for (w in words) {
            if (w in candTokens && w !in expTokens) penalty += 125.0
        }
        return penalty
    }

    private fun reorderSearchResults(items: List<MediaItem>, query: String): List<MediaItem> {
        if (items.size <= 1) return items
        return items.sortedBy {
            when {
                it.isLive -> 2
                unwantedVariantPenalty("${it.title} ${it.sourceTitle}", query) > 0.0 -> 1
                else -> 0
            }
        }
    }

    private fun scoreCandidate(c: MediaItem, wantTitle: String, wantArtist: String, expectedMs: Long): Double {
        if (c.isLive) return -10_000.0
        var score = 0.0
        val tokenRe = Regex("[0-9a-zа-яё]+")
        val candTitle = "${c.title} ${c.sourceTitle}".lowercase()
        val candArtist = c.artist.lowercase()
        val candUploader = c.uploader.lowercase()
        val candUrl = (c.sourceUrl ?: "").lowercase()
        val hay = "$candUploader $candArtist $candTitle"
        val wTitle = wantTitle.lowercase()
        val wArtist = wantArtist.lowercase()
        val expText = "$wArtist $wTitle"

        if ("/shorts/" in candUrl && (expectedMs <= 0L || expectedMs > 45_000L)) {
            score -= 250.0
        }

        if (expectedMs > 0L) {
            if (c.durationMs <= 0L) {
                score -= 180.0
            } else {
                val diffSec = kotlin.math.abs(expectedMs - c.durationMs) / 1000.0
                val expSec = expectedMs / 1000.0
                score += when {
                    expSec >= 1200.0 && diffSec <= expSec * 0.06 -> 55.0
                    diffSec <= 3.0 -> 70.0
                    diffSec <= 8.0 -> 48.0
                    diffSec <= 15.0 -> 20.0
                    diffSec <= 30.0 -> -20.0
                    diffSec <= 60.0 -> -90.0
                    else -> -220.0
                }
            }
        } else if (c.durationMs > 720_000L && "mix" !in expText && "concert" !in expText && "час" !in expText) {
            score -= 140.0
        }

        val titleTokens = tokenRe.findAll(wTitle).map { it.value }.toSet()
        val artistTokens = tokenRe.findAll(wArtist).map { it.value }.toSet()
        val hayTokens = tokenRe.findAll(hay).map { it.value }.toSet()
        val upTokens = tokenRe.findAll(candUploader).map { it.value }.toSet()

        if (candUploader.endsWith("- topic") || candArtist.endsWith("- topic")) {
            score += 55.0
        } else if (artistTokens.isNotEmpty() && artistTokens.any { it in upTokens }) {
            score += 20.0
        }
        if ("official audio" in candTitle || "(audio)" in candTitle || "[audio]" in candTitle) {
            score += 24.0
        } else if ("lyric" in candTitle || "текст" in candTitle) {
            score += 8.0
        }
        if (("official video" in candTitle || "official music video" in candTitle) && "audio" !in candTitle) {
            score -= 8.0
        }

        if (titleTokens.isNotEmpty()) {
            val hits = titleTokens.count { it in hayTokens }
            score += (hits.toDouble() / titleTokens.size.toDouble()) * 42.0
        } else if (wTitle.isNotEmpty() && wTitle in hay) {
            score += 30.0
        }
        if (artistTokens.isNotEmpty()) {
            val hits = artistTokens.count { it in hayTokens }
            if (hits == 0) {
                score -= 75.0
            } else {
                score += (hits.toDouble() / artistTokens.size.toDouble()) * 28.0
            }
        }
        score -= unwantedVariantPenalty("${c.title} ${c.sourceTitle}", expText)
        return score
    }

    private fun streamHeadersForUrl(streamUrl: String): Map<String, String> {
        val low = streamUrl.lowercase()
        return when {
            "c=android_vr" in low -> mapOf("User-Agent" to OkHttpDownloader.USER_AGENT)
            "c=ios" in low -> mapOf("User-Agent" to "com.google.ios.youtube/19.29.1 (iPhone16,2; U; CPU iOS 17_5_1 like Mac OS X)")
            "c=android" in low -> mapOf("User-Agent" to "com.google.android.youtube/19.29.37 (Linux; U; Android 14) gzip")
            else -> mapOf("User-Agent" to OkHttpDownloader.USER_AGENT)
        }
    }

    private fun fetchHlsText(url: String): String {
        val client = OkHttpDownloader.getInstance().client
        val req = Request.Builder()
            .url(url)
            .header("User-Agent", OkHttpDownloader.USER_AGENT)
            .build()
        return client.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) throw IllegalStateException("HLS HTTP ${resp.code}")
            resp.body?.string() ?: ""
        }
    }

    private fun downloadBytesSafe(url: String, destFile: File): Boolean {
        val client = OkHttpDownloader.getInstance().streamClient
        val req = Request.Builder()
            .url(url)
            .header("User-Agent", OkHttpDownloader.USER_AGENT)
            .build()
        return runCatching {
            client.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) return@use false
                val bytes = resp.body?.bytes() ?: return@use false
                if (bytes.isEmpty()) return@use false
                destFile.writeBytes(bytes)
                true
            }
        }.getOrDefault(false)
    }

    private fun remuxHlsToPreview(hlsUrl: String, cacheKeySource: String): StreamTarget.LocalFile {
        settings.previewDir.mkdirs()
        val dest = File(settings.previewDir, "prev_${sha16(cacheKeySource)}.m4a")
        if (dest.isFile && dest.length() > 2048) {
            return StreamTarget.LocalFile(dest, "audio/mp4")
        }
        val tmp = File(settings.previewDir, "prev_${sha16(cacheKeySource)}.part.m4a")
        tmp.delete()

        // Download HLS manifest + segments via OkHttp (avoids HTTPS/TLS failures inside ffmpeg-kit-audio)
        val hlsDir = File(settings.previewDir, "hls_${sha16(cacheKeySource)}_${System.nanoTime()}")
        var localRemuxOk = false
        try {
            var manifestUrl = hlsUrl
            var playlistText = fetchHlsText(manifestUrl)
            if ("#EXT-X-STREAM-INF" in playlistText) {
                val childLine = playlistText.lines()
                    .map { it.trim() }
                    .firstOrNull { it.isNotEmpty() && !it.startsWith("#") }
                if (!childLine.isNullOrBlank()) {
                    manifestUrl = URI(manifestUrl).resolve(childLine).toString()
                    playlistText = fetchHlsText(manifestUrl)
                }
            }

            val baseUri = URI(manifestUrl)
            val lines = playlistText.lines()
            val urlToLocal = LinkedHashMap<String, String>()
            val uriAttrRe = Regex("""URI="([^"]+)"""")
            var segCounter = 0

            val rewrittenLines = mutableListOf<String>()
            for (rawLine in lines) {
                val line = rawLine.trim()
                if (line.isEmpty()) continue
                if (line.startsWith("#")) {
                    val newLine = if ((line.startsWith("#EXT-X-MAP:") || line.startsWith("#EXT-X-KEY:")) && "URI=\"" in line) {
                        uriAttrRe.replace(line) { m ->
                            val rawUri = m.groupValues[1]
                            val absUrl = runCatching { baseUri.resolve(rawUri).toString() }.getOrDefault(rawUri)
                            val localName = urlToLocal.getOrPut(absUrl) {
                                val ext = if (line.startsWith("#EXT-X-KEY:")) "key" else "mp4"
                                "meta_${segCounter++}.$ext"
                            }
                            "URI=\"$localName\""
                        }
                    } else {
                        line
                    }
                    rewrittenLines.add(newLine)
                } else {
                    val absUrl = runCatching { baseUri.resolve(line).toString() }.getOrDefault(line)
                    val pathPart = absUrl.substringBefore('?').lowercase()
                    val ext = when {
                        pathPart.endsWith(".m4s") -> "m4s"
                        pathPart.endsWith(".mp4") -> "mp4"
                        pathPart.endsWith(".mp3") -> "mp3"
                        pathPart.endsWith(".aac") -> "aac"
                        pathPart.endsWith(".opus") -> "opus"
                        pathPart.endsWith(".ogg") -> "ogg"
                        else -> "ts"
                    }
                    val localName = urlToLocal.getOrPut(absUrl) { "seg_${segCounter++}.$ext" }
                    rewrittenLines.add(localName)
                }
            }

            if (urlToLocal.isNotEmpty()) {
                hlsDir.mkdirs()
                val entries = urlToLocal.entries.toList()
                val pool = Executors.newFixedThreadPool(minOf(4, entries.size))
                val latch = CountDownLatch(entries.size)
                var failedCount = 0
                val lock = Any()
                for ((remote, localName) in entries) {
                    pool.execute {
                        try {
                            if (!downloadBytesSafe(remote, File(hlsDir, localName))) {
                                synchronized(lock) { failedCount++ }
                            }
                        } finally {
                            latch.countDown()
                        }
                    }
                }
                latch.await(90, TimeUnit.SECONDS)
                pool.shutdown()

                if (failedCount == 0) {
                    val localM3u8 = File(hlsDir, "local.m3u8")
                    localM3u8.writeText(rewrittenLines.joinToString("\n"))

                    val copySession = FFmpegKit.executeWithArguments(
                        arrayOf(
                            "-y", "-allowed_extensions", "ALL", "-protocol_whitelist", "file,crypto",
                            "-i", localM3u8.absolutePath, "-vn", "-c:a", "copy", "-movflags", "+faststart",
                            tmp.absolutePath
                        )
                    )
                    if (ReturnCode.isSuccess(copySession.returnCode) && tmp.isFile && tmp.length() > 2048) {
                        localRemuxOk = true
                    } else {
                        tmp.delete()
                        val aacSession = FFmpegKit.executeWithArguments(
                            arrayOf(
                                "-y", "-allowed_extensions", "ALL", "-protocol_whitelist", "file,crypto",
                                "-i", localM3u8.absolutePath, "-vn", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart",
                                tmp.absolutePath
                            )
                        )
                        if (ReturnCode.isSuccess(aacSession.returnCode) && tmp.isFile && tmp.length() > 2048) {
                            localRemuxOk = true
                        }
                    }
                }
            }
        } catch (_: Throwable) {
        } finally {
            runCatching { hlsDir.deleteRecursively() }
        }

        if (!localRemuxOk) {
            tmp.delete()
            val directSession = FFmpegKit.executeWithArguments(
                arrayOf(
                    "-y", "-user_agent", OkHttpDownloader.USER_AGENT,
                    "-i", hlsUrl, "-vn", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart",
                    tmp.absolutePath
                )
            )
            localRemuxOk = ReturnCode.isSuccess(directSession.returnCode) && tmp.isFile && tmp.length() > 2048
        }

        if (localRemuxOk && tmp.isFile && tmp.length() > 2048) {
            dest.delete()
            if (!tmp.renameTo(dest)) {
                tmp.copyTo(dest, overwrite = true)
                tmp.delete()
            }
            return StreamTarget.LocalFile(dest, "audio/mp4")
        }
        tmp.delete()
        throw IllegalStateException("Не удалось преобразовать HLS-поток")
    }

    private fun extractAudioTarget(sourceUrl: String, platform: String, dataSaver: Boolean): StreamTarget {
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
            return StreamTarget.Remote(
                RemoteStreamInfo(
                    url = sourceUrl,
                    mime = directMime,
                    headers = mapOf("User-Agent" to OkHttpDownloader.USER_AGENT),
                    expiresAtMs = System.currentTimeMillis() + 2 * 60 * 60_000L
                )
            )
        }
        val svc = runCatching { NewPipe.getServiceByUrl(sourceUrl) }.getOrNull() ?: when {
            platform == "soundcloud" || "soundcloud.com" in sourceUrl -> ServiceList.SoundCloud
            platform == "bandcamp" || "bandcamp.com" in sourceUrl -> ServiceList.Bandcamp
            else -> ServiceList.YouTube
        }
        val ex = svc.getStreamExtractor(sourceUrl)
        ex.fetchPage()
        val allAudioStreams: List<AudioStream> = (ex.audioStreams ?: emptyList())
            .filter { it.isUrl && !it.content.isNullOrBlank() }
        val fullAudioStreams = allAudioStreams.filter { "/preview/" !in it.content.lowercase() }
        val audioStreams = fullAudioStreams.ifEmpty {
            if ("soundcloud.com" in sourceUrl.lowercase() && allAudioStreams.isNotEmpty()) {
                // Skip 30s Go+ preview snippets so fallback finds full version
                emptyList()
            } else {
                allAudioStreams
            }
        }
        if (audioStreams.isEmpty()) {
            val muxedFallback = (ex.videoStreams ?: emptyList())
                .filter { it.isUrl && !it.content.isNullOrBlank() && !it.isVideoOnly && it.format == MediaFormat.MPEG_4 }
                .firstOrNull { ".m3u8" !in it.content.lowercase() }
            if (muxedFallback != null) {
                return StreamTarget.Remote(
                    RemoteStreamInfo(
                        url = muxedFallback.content,
                        mime = "audio/mp4",
                        headers = streamHeadersForUrl(muxedFallback.content),
                        expiresAtMs = System.currentTimeMillis() + 15 * 60_000L
                    )
                )
            }
            throw IllegalStateException("Аудиопоток не найден")
        }

        val progressive = audioStreams.filter {
            it.deliveryMethod == DeliveryMethod.PROGRESSIVE_HTTP && ".m3u8" !in it.content.lowercase()
        }
        val pool = progressive.ifEmpty { audioStreams }
        val compatible = pool.filter {
            it.format == MediaFormat.M4A || it.format == MediaFormat.WEBMA_OPUS || it.format == MediaFormat.MP3 || it.format == MediaFormat.OPUS
        }.ifEmpty { pool }

        val picked = if (dataSaver) {
            compatible.minByOrNull { it.averageBitrate.takeIf { b -> b > 0 } ?: 128 }
        } else {
            compatible.maxByOrNull {
                val fmtBoost = when (it.format) {
                    MediaFormat.M4A -> 30
                    MediaFormat.MP3 -> 20
                    MediaFormat.WEBMA_OPUS -> 10
                    else -> 0
                }
                fmtBoost + (it.averageBitrate.coerceAtLeast(64))
            }
        } ?: compatible.first()

        if (picked.deliveryMethod == DeliveryMethod.HLS || ".m3u8" in picked.content.lowercase()) {
            return remuxHlsToPreview(picked.content, sourceUrl)
        }

        val mime = when (picked.format) {
            MediaFormat.M4A -> "audio/mp4"
            MediaFormat.MP3 -> "audio/mpeg"
            MediaFormat.WEBMA_OPUS, MediaFormat.WEBMA -> "audio/webm"
            MediaFormat.OPUS -> "audio/ogg; codecs=opus"
            else -> "audio/mp4"
        }
        return StreamTarget.Remote(
            RemoteStreamInfo(
                url = picked.content,
                mime = mime,
                headers = streamHeadersForUrl(picked.content),
                expiresAtMs = System.currentTimeMillis() + 15 * 60_000L
            )
        )
    }

    fun cacheTrackAudio(
        trackId: Long,
        formatOverride: String? = null,
        exportMusicOverride: Boolean? = null
    ): JSONObject {
        synchronized(lockFor("aud:$trackId")) {
            val cur = db.getTrack(trackId) ?: throw IllegalStateException("Трек не найден")
            val s = settings.load()
            val targetFmt = (formatOverride ?: s.optString("download_format", "mp3")).lowercase()
                .let { if (it in setOf("mp3", "flac", "original")) it else "mp3" }
            val exportMusic = exportMusicOverride ?: s.optBoolean("export_to_music", true)

            val af = if (cur.isNull("audio_file")) null else cur.optString("audio_file", "")
            if (!af.isNullOrBlank()) {
                val existing = File(settings.audioDir, af)
                if (existing.isFile && existing.length() > 1024) {
                    val curExt = existing.extension.lowercase()
                    val finalFile = if (targetFmt != "original" && curExt != targetFmt) {
                        val conv = File(settings.audioDir, "tr_$trackId.$targetFmt")
                        if (transcodeAudioWithFfmpeg(existing, conv, targetFmt, cur)) {
                            if (conv.absolutePath != existing.absolutePath) existing.delete()
                            conv
                        } else {
                            conv.delete()
                            existing
                        }
                    } else existing
                    val mime = mimeForFile(finalFile)
                    val updated = db.updateTrackMedia(trackId, audioFile = finalFile.name, audioMime = mime) ?: cur
                    if (exportMusic) runCatching { exportTrackToDeviceMusic(updated, finalFile) }
                    if (s.optBoolean("auto_download_video", false) && !s.optBoolean("data_saver", false) && !updated.optBoolean("is_video_cached", false)) {
                        return runCatching { cacheTrackVideo(trackId) }.getOrNull() ?: updated
                    }
                    return updated
                }
            }

            val srcUrl = runCatching { ensureTrackSourceUrl(cur) }.getOrDefault("")
            val ds = s.optBoolean("data_saver", false)
            val refreshed = db.getTrack(trackId) ?: cur
            val srcType = refreshed.optString("source_type", "youtube")
            val updated = try {
                if (!srcUrl.startsWith("http")) throw IllegalStateException("Пустой источник")
                downloadAndSaveAudio(trackId, refreshed, srcUrl, srcType, ds, targetFmt)
            } catch (firstErr: Throwable) {
                val title = refreshed.optString("title", "")
                val artist = refreshed.optString("artist", "")
                val candidates = collectFallbackCandidates(title, artist, refreshed.optLong("duration_ms", 0L), srcUrl.ifBlank { null })
                var result: JSONObject? = null
                for (alt in candidates.take(6)) {
                    val altUrl = alt.sourceUrl ?: continue
                    val tryRes = runCatching {
                        val covFile = if (refreshed.isNull("cover_file") && !ds && !alt.thumbnail.isNullOrBlank()) {
                            downloadCoverHashed(alt.thumbnail)
                        } else null
                        if (alt.platform != "youtube") {
                            File(settings.videoDir, "vid_tr_$trackId.mp4").delete()
                        }
                        db.updateTrackMedia(
                            trackId,
                            sourceUrl = altUrl,
                            sourceId = alt.sourceId,
                            sourceTitle = alt.sourceTitle,
                            coverFile = covFile,
                            clearVideo = (alt.platform != "youtube")
                        )
                        if (!alt.thumbnail.isNullOrBlank()) db.updateTrackCover(trackId, covFile, alt.thumbnail)
                        db.setTrackSourceType(trackId, alt.platform)
                        downloadAndSaveAudio(trackId, db.getTrack(trackId) ?: refreshed, altUrl, alt.platform, ds, targetFmt)
                    }.getOrNull()
                    if (tryRes != null) {
                        result = tryRes
                        break
                    }
                }
                result ?: throw firstErr
            }
            val savedName = updated.optString("audio_file", "")
            val savedFile = if (savedName.isNotEmpty()) File(settings.audioDir, savedName) else null
            if (exportMusic && savedFile != null && savedFile.isFile) {
                runCatching { exportTrackToDeviceMusic(updated, savedFile) }
            }
            if (s.optBoolean("auto_download_video", false) && !ds && !updated.optBoolean("is_video_cached", false)) {
                return runCatching { cacheTrackVideo(trackId) }.getOrNull() ?: updated
            }
            return updated
        }
    }

    private fun downloadAndSaveAudio(
        trackId: Long,
        cur: JSONObject,
        srcUrl: String,
        srcType: String,
        ds: Boolean,
        targetFmt: String = "mp3"
    ): JSONObject {
        val target = extractAudioTarget(srcUrl, srcType, ds)
        val rawExt: String
        val rawFile: File
        if (target is StreamTarget.LocalFile) {
            rawExt = target.file.extension.ifEmpty { "m4a" }.lowercase()
            rawFile = File(settings.audioDir, "tr_${trackId}_raw.$rawExt")
            target.file.copyTo(rawFile, overwrite = true)
        } else {
            val remote = (target as StreamTarget.Remote).info
            rawExt = when {
                "flac" in remote.mime -> "flac"
                "webm" in remote.mime -> "webm"
                "mpeg" in remote.mime -> "mp3"
                else -> "m4a"
            }
            rawFile = File(settings.audioDir, "tr_${trackId}_raw.$rawExt")
            downloadStreamToFile(remote, rawFile)
        }
        val finalFile = if (targetFmt != "original" && rawExt != targetFmt) {
            val dest = File(settings.audioDir, "tr_$trackId.$targetFmt")
            if (transcodeAudioWithFfmpeg(rawFile, dest, targetFmt, cur)) {
                rawFile.delete()
                dest
            } else {
                dest.delete()
                val keep = File(settings.audioDir, "tr_$trackId.$rawExt")
                keep.delete()
                rawFile.renameTo(keep)
                keep
            }
        } else {
            val dest = File(settings.audioDir, "tr_$trackId.$rawExt")
            dest.delete()
            rawFile.renameTo(dest)
            dest
        }
        val mime = mimeForFile(finalFile)
        return db.updateTrackMedia(trackId, audioFile = finalFile.name, audioMime = mime) ?: cur
    }

    private fun transcodeAudioWithFfmpeg(input: File, output: File, targetFmt: String, track: JSONObject): Boolean {
        val tmpOut = File(output.parentFile, "tmp_${output.name}")
        tmpOut.delete()
        val covUrl = track.optString("cover_url", "")
        val covFile = if (covUrl.startsWith("/api/covers/")) {
            File(settings.coversDir, covUrl.removePrefix("/api/covers/")).takeIf { it.isFile && it.length() > 100 }
        } else null

        val args = mutableListOf("-hide_banner", "-loglevel", "error", "-y", "-i", input.absolutePath)
        if (covFile != null) {
            args.addAll(listOf("-i", covFile.absolutePath, "-map", "0:a:0", "-map", "1:v:0", "-disposition:v:0", "attached_pic"))
        } else {
            args.add("-vn")
        }
        if (targetFmt == "flac") {
            args.addAll(listOf("-c:a", "flac", "-compression_level", "5"))
        } else {
            args.addAll(listOf("-c:a", "libmp3lame", "-b:a", "320k", "-id3v2_version", "3"))
        }
        if (covFile != null) {
            args.addAll(listOf("-c:v", "mjpeg"))
        }
        val title = track.optString("title", "").trim()
        val artist = track.optString("artist", "").trim()
        if (title.isNotEmpty()) args.addAll(listOf("-metadata", "title=$title"))
        if (artist.isNotEmpty()) args.addAll(listOf("-metadata", "artist=$artist"))
        args.addAll(listOf("-metadata", "album=AmorikFM", tmpOut.absolutePath))

        val session = FFmpegKit.executeWithArguments(args.toTypedArray())
        if (ReturnCode.isSuccess(session.returnCode) && tmpOut.isFile && tmpOut.length() > 1024) {
            output.delete()
            if (!tmpOut.renameTo(output)) {
                tmpOut.copyTo(output, overwrite = true)
                tmpOut.delete()
            }
            return true
        }
        tmpOut.delete()
        return false
    }

    fun sanitizeTrackFilename(artist: String, title: String, ext: String): String {
        val baseRaw = if (artist.isBlank()) title.trim() else "${artist.trim()} - ${title.trim()}"
        val clean = baseRaw.replace(Regex("""[\\/:*?"<>|\u0000-\u001F]"""), "_")
            .replace(Regex("""\s+"""), " ")
            .trim()
            .ifEmpty { "track" }
            .take(120)
            .trimEnd('.')
        return "$clean.${ext.trimStart('.')}"
    }

    fun exportTrackToDeviceMusic(track: JSONObject, srcFile: File): String {
        val ext = srcFile.extension.lowercase().ifEmpty { "mp3" }
        val fileName = sanitizeTrackFilename(track.optString("artist", ""), track.optString("title", "Track"), ext)
        val mime = mimeForFile(srcFile)
        val artist = track.optString("artist", "").trim()
        val title = track.optString("title", "").trim()

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val relPath = "${Environment.DIRECTORY_MUSIC}/AmorikFM"
            val resolver = context.contentResolver
            runCatching {
                resolver.query(
                    MediaStore.Audio.Media.EXTERNAL_CONTENT_URI,
                    arrayOf(MediaStore.Audio.Media._ID),
                    "${MediaStore.Audio.Media.DISPLAY_NAME}=? AND ${MediaStore.Audio.Media.RELATIVE_PATH} LIKE ?",
                    arrayOf(fileName, "%AmorikFM%"),
                    null
                )?.use { c ->
                    while (c.moveToNext()) {
                        val existingId = c.getLong(0)
                        resolver.delete(ContentUris.withAppendedId(MediaStore.Audio.Media.EXTERNAL_CONTENT_URI, existingId), null, null)
                    }
                }
            }
            val cv = ContentValues().apply {
                put(MediaStore.Audio.Media.DISPLAY_NAME, fileName)
                put(MediaStore.Audio.Media.MIME_TYPE, mime)
                put(MediaStore.Audio.Media.RELATIVE_PATH, relPath)
                if (title.isNotEmpty()) put(MediaStore.Audio.Media.TITLE, title)
                if (artist.isNotEmpty()) put(MediaStore.Audio.Media.ARTIST, artist)
                put(MediaStore.Audio.Media.ALBUM, "AmorikFM")
                put(MediaStore.Audio.Media.IS_MUSIC, 1)
                put(MediaStore.Audio.Media.IS_PENDING, 1)
            }
            val uri = resolver.insert(MediaStore.Audio.Media.EXTERNAL_CONTENT_URI, cv)
                ?: throw IllegalStateException("Не удалось создать файл в Music/AmorikFM")
            resolver.openOutputStream(uri)?.use { out ->
                srcFile.inputStream().buffered(65536).use { inp -> inp.copyTo(out) }
            }
            cv.clear()
            cv.put(MediaStore.Audio.Media.IS_PENDING, 0)
            resolver.update(uri, cv, null, null)
            return "$relPath/$fileName"
        } else {
            @Suppress("DEPRECATION")
            val dir = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC), "AmorikFM")
            dir.mkdirs()
            val dest = File(dir, fileName)
            srcFile.copyTo(dest, overwrite = true)
            return dest.absolutePath
        }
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
        if (plat == "local" && !force) {
            return JSONObject().put("has_video", false).put("is_full_video", false).put("is_video_cached", false).put("video_url", JSONObject.NULL)
        }
        if (!track.isNull("has_video") && !track.optBoolean("has_video", true) && !force) {
            return JSONObject().put("has_video", false).put("is_full_video", false).put("is_video_cached", false).put("video_url", JSONObject.NULL)
        }

        val candidatesUrl = mutableListOf<String>()
        val directYt = srcUrl.takeIf { "youtube.com" in it.lowercase() || "youtu.be" in it.lowercase() || "music.youtube.com" in it.lowercase() }
        if (directYt != null) candidatesUrl.add(directYt)
        val art = track.optString("artist", "")
        val ttl = track.optString("title", "")
        val dur = track.optLong("duration_ms", 0L)

        var chosenEx: org.schabi.newpipe.extractor.stream.StreamExtractor? = null
        var resolvedYtUrl = ""
        for (u in candidatesUrl) {
            val ex = runCatching { ServiceList.YouTube.getStreamExtractor(u).also { it.fetchPage() } }.getOrNull()
            if (ex != null) {
                chosenEx = ex
                resolvedYtUrl = u
                break
            }
        }
        if (chosenEx == null && (art.isNotBlank() || ttl.isNotBlank())) {
            val q = "${cleanMetaForLyrics(art)} ${cleanMetaForLyrics(ttl)}".trim()
            if (q.length >= 2) {
                val ytItems = runCatching { searchPlatform("youtube", q, 1, 6) }.getOrNull().orEmpty()
                val sorted = ytItems.filter { !it.sourceUrl.isNullOrBlank() }
                    .sortedByDescending { item ->
                        scoreCandidate(item, ttl, art, dur) +
                            if (!item.uploader.endsWith("- Topic", ignoreCase = true) && !item.artist.endsWith("- Topic", ignoreCase = true)) 0.15 else 0.0
                    }
                for (cand in sorted.take(2)) {
                    val u = cand.sourceUrl ?: continue
                    val ex = runCatching { ServiceList.YouTube.getStreamExtractor(u).also { it.fetchPage() } }.getOrNull()
                    if (ex != null) {
                        chosenEx = ex
                        resolvedYtUrl = u
                        break
                    }
                }
            }
        }
        val ex = chosenEx
            ?: run {
                db.updateTrackMedia(trackId, videoHasClip = false)
                return JSONObject().put("has_video", false).put("is_full_video", false).put("is_video_cached", false).put("video_url", JSONObject.NULL)
            }

        val candidates: List<VideoStream> = ((ex.videoStreams ?: emptyList()) + (ex.videoOnlyStreams ?: emptyList()))
            .filter { it.format == MediaFormat.MPEG_4 }
            .ifEmpty { (ex.videoStreams ?: emptyList()) + (ex.videoOnlyStreams ?: emptyList()) }

        val best = pickCompactVideoStream(candidates)
            ?: run {
                db.updateTrackMedia(trackId, videoHasClip = false)
                return JSONObject().put("has_video", false).put("is_full_video", false).put("is_video_cached", false).put("video_url", JSONObject.NULL)
            }

        val h = parseHeight(best.resolution).coerceAtLeast(240)
        val uploader = runCatching { ex.uploaderName ?: "" }.getOrDefault("")
        val hasClip = !resolvedYtUrl.contains("music.youtube.com", true) && !uploader.endsWith("- Topic", ignoreCase = true)
        db.updateTrackMedia(trackId, videoHasClip = hasClip)
        streamCache["vid:$trackId"] = RemoteStreamInfo(
            url = best.content,
            mime = if (best.format == MediaFormat.WEBM) "video/webm" else "video/mp4",
            headers = streamHeadersForUrl(best.content),
            expiresAtMs = System.currentTimeMillis() + 15 * 60_000L
        )
        val allowed = hasClip || force
        return JSONObject()
            .put("has_video", true)
            .put("is_full_video", hasClip)
            .put("is_video_cached", false)
            .put("video_url", if (allowed) "/api/tracks/$trackId/video" else JSONObject.NULL)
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

    fun removeTrackVideoCache(trackId: Long): JSONObject {
        synchronized(lockFor("vid:$trackId")) {
            val cur = db.getTrack(trackId) ?: throw IllegalStateException("Трек не найден")
            File(settings.videoDir, "vid_$trackId.mp4").delete()
            File(settings.videoDir, "vid_tr_$trackId.mp4").delete()
            val vf = if (cur.isNull("video_file")) null else cur.optString("video_file", "")
            if (!vf.isNullOrBlank()) File(settings.videoDir, vf).delete()
            return db.updateTrackMedia(trackId, clearVideo = true) ?: cur
        }
    }

    fun resolveTrackLoudnessGain(trackId: Long): Double {
        val tr = db.getTrack(trackId) ?: return 1.0
        if (!tr.isNull("loudness_db")) return tr.optDouble("loudness_gain", 1.0)
        val srcUrl = if (tr.isNull("source_url")) "" else tr.optString("source_url", "")
        if ("youtube.com" in srcUrl.lowercase() || "youtu.be" in srcUrl.lowercase() || "music.youtube.com" in srcUrl.lowercase()) {
            val vid = Regex("""(?:v=|youtu\.be/|shorts/)([A-Za-z0-9_-]{11})""").find(srcUrl)?.groupValues?.get(1)
            if (!vid.isNullOrBlank()) {
                val dbVal = fetchYoutubeLoudnessDb(vid)
                if (dbVal != null) {
                    db.setTrackLoudnessDb(trackId, dbVal)
                    return db.loudnessDbToGain(dbVal)
                }
            }
        }
        val af = if (tr.isNull("audio_file")) null else tr.optString("audio_file", "")
        if (!af.isNullOrBlank()) {
            val file = File(settings.audioDir, af)
            if (file.isFile && file.length() > 1024) {
                val measured = measureFfmpegLoudnessDb(file)
                if (measured != null) {
                    db.setTrackLoudnessDb(trackId, measured)
                    return db.loudnessDbToGain(measured)
                }
            }
        }
        return 1.0
    }

    private fun fetchYoutubeLoudnessDb(videoId: String): Double? {
        return runCatching {
            val payload = JSONObject()
                .put("videoId", videoId)
                .put(
                    "context",
                    JSONObject().put(
                        "client",
                        JSONObject()
                            .put("clientName", "ANDROID_VR")
                            .put("clientVersion", "1.60.19")
                            .put("hl", "ru")
                            .put("gl", "RU")
                    )
                )
            val req = Request.Builder()
                .url("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
                .header("User-Agent", "com.google.android.apps.youtube.vr.oculus/1.60.19 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1)")
                .post(payload.toString().toRequestBody("application/json; charset=utf-8".toMediaType()))
                .build()
            val bodyStr = http.newCall(req).execute().use { resp ->
                if (resp.isSuccessful) resp.body?.string() else null
            } ?: return@runCatching null
            val root = JSONObject(bodyStr)
            val ac = root.optJSONObject("playerConfig")?.optJSONObject("audioConfig") ?: return@runCatching null
            val v = if (ac.has("loudnessDb")) ac.optDouble("loudnessDb")
            else if (ac.has("perceptualLoudnessDb")) ac.optDouble("perceptualLoudnessDb")
            else return@runCatching null
            v.takeIf { !it.isNaN() && !it.isInfinite() }
        }.getOrNull()
    }

    private fun measureFfmpegLoudnessDb(file: File): Double? {
        return runCatching {
            val session = FFmpegKit.executeWithArguments(
                arrayOf("-hide_banner", "-t", "45", "-i", file.absolutePath, "-af", "volumedetect", "-f", "null", "-")
            )
            val logs = session.allLogsAsString ?: ""
            val m = Regex("""mean_volume:\s*([-+]?\d+(?:\.\d+)?)\s*dB""").find(logs) ?: return@runCatching null
            val meanDb = m.groupValues[1].toDoubleOrNull() ?: return@runCatching null
            (meanDb - (-16.0)).coerceIn(-16.0, 14.0)
        }.getOrNull()
    }

    fun decodeQrImageBytes(bytes: ByteArray): String? {
        val bmp = android.graphics.BitmapFactory.decodeByteArray(bytes, 0, bytes.size) ?: return null
        val w = bmp.width
        val h = bmp.height
        val pixels = IntArray(w * h)
        bmp.getPixels(pixels, 0, w, 0, 0, w, h)
        bmp.recycle()
        val source = com.google.zxing.RGBLuminanceSource(w, h, pixels)
        val bitmap = com.google.zxing.BinaryBitmap(com.google.zxing.common.HybridBinarizer(source))
        return runCatching {
            com.google.zxing.MultiFormatReader().decode(bitmap)?.text?.trim()?.takeIf { it.isNotEmpty() }
        }.getOrNull()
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
        return when (val target = extractAudioTarget(url, if ("soundcloud" in url) "soundcloud" else "youtube", true)) {
            is StreamTarget.LocalFile -> target.file to target.mime
            is StreamTarget.Remote -> {
                downloadStreamToFile(target.info, dest)
                dest to target.info.mime
            }
        }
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
        streamHttp.newCall(req).execute().use { resp ->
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

    private fun downloadParallelChunks(info: RemoteStreamInfo, tmp: File, total: Long, ignoredChunks: Int) {
        RandomAccessFile(tmp, "rw").use { it.setLength(total) }
        val step = 4L * 1024L * 1024L
        val ranges = mutableListOf<Pair<Long, Long>>()
        var pos = 0L
        while (pos < total) {
            val end = minOf(total - 1, pos + step - 1)
            ranges.add(pos to end)
            pos = end + 1
        }
        val exec = Executors.newFixedThreadPool(minOf(4, ranges.size))
        val latch = CountDownLatch(ranges.size)
        val errRef = AtomicReference<Throwable?>(null)
        for ((start, end) in ranges) {
            exec.execute {
                try {
                    var lastErr: Throwable = IllegalStateException("Chunk error")
                    var ok = false
                    for (attempt in 0 until 3) {
                        try {
                            val req = Request.Builder().url(info.url).apply {
                                info.headers.forEach { (k, v) -> header(k, v) }
                                header("Range", "bytes=$start-$end")
                            }.build()
                            streamHttp.newCall(req).execute().use { resp ->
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
                            ok = true
                            break
                        } catch (t: Throwable) {
                            lastErr = t
                            Thread.sleep(250L * (attempt + 1))
                        }
                    }
                    if (!ok) throw lastErr
                } catch (t: Throwable) {
                    errRef.compareAndSet(null, t)
                } finally {
                    latch.countDown()
                }
            }
        }
        latch.await(900, TimeUnit.SECONDS)
        exec.shutdown()
        errRef.get()?.let { throw it }
    }

    fun getOrFetchTrackLyrics(trackId: Long, forceRefresh: Boolean = false): JSONObject {
        val track = db.getTrack(trackId) ?: throw IllegalStateException("Трек не найден")
        if (!forceRefresh) {
            db.getTrackLyrics(trackId)?.let { (plain, synced) ->
                if (!plain.isNullOrBlank() || !synced.isNullOrBlank()) {
                    val disp = plain ?: stripLrcTimestamps(synced!!)
                    return JSONObject()
                        .put("lyrics", disp)
                        .put("synced_lyrics", synced ?: JSONObject.NULL)
                        .put("source", "Кэш медиатеки")
                        .put("cached", true)
                }
            }
        }
        val res = lookupExternalLyrics(
            track.optString("title", ""),
            track.optString("artist", ""),
            track.optLong("duration_ms", 0L),
            if (track.isNull("source_url")) null else track.optString("source_url", "")
        )
        db.saveTrackLyrics(
            trackId,
            res.optString("lyrics", ""),
            if (res.isNull("synced_lyrics")) null else res.optString("synced_lyrics", "")
        )
        return res
    }

    fun lookupExternalLyrics(rawTitle: String, rawArtist: String, durationMs: Long, sourceUrl: String?): JSONObject {
        val cleanTitle = cleanMetaForLyrics(rawTitle)
        val cleanArtist = cleanMetaForLyrics(rawArtist)
        val primaryArtist = cleanArtist.split(",", "&").first().split(" feat", ignoreCase = true).first().trim()

        // 1) LRCLIB exact
        fetchLrclibExact(cleanTitle, cleanArtist, durationMs)?.let { return it }

        // 2) LRCLIB search cascade
        val urls = mutableListOf(
            "https://lrclib.net/api/search?track_name=${encParam(cleanTitle)}&artist_name=${encParam(cleanArtist)}"
        )
        if (primaryArtist.isNotEmpty() && primaryArtist != cleanArtist) {
            urls.add("https://lrclib.net/api/search?track_name=${encParam(cleanTitle)}&artist_name=${encParam(primaryArtist)}")
        }
        urls.add("https://lrclib.net/api/search?q=${encParam("$primaryArtist $cleanTitle".trim())}")
        if (cleanTitle.length >= 4) {
            urls.add("https://lrclib.net/api/search?q=${encParam(cleanTitle)}")
        }
        for (u in urls) {
            fetchLrclibSearch(u, cleanTitle, cleanArtist, durationMs)?.let { return it }
        }

        // 3) lyrics.ovh
        for (art in listOf(cleanArtist, primaryArtist).distinct()) {
            if (art.isBlank() || cleanTitle.isBlank()) continue
            val lovhUrl = "https://api.lyrics.ovh/v1/${encPath(art)}/${encPath(cleanTitle)}"
            val txt = runCatching {
                val req = Request.Builder().url(lovhUrl).header("User-Agent", "AmorikFM/2.2.0").build()
                http.newCall(req).execute().use { r ->
                    if (!r.isSuccessful) null
                    else JSONObject(r.body?.string() ?: "{}").optString("lyrics", "").trim().takeIf { it.isNotEmpty() }
                }
            }.getOrNull()
            if (txt != null) {
                return JSONObject().put("lyrics", txt).put("synced_lyrics", JSONObject.NULL).put("source", "Lyrics.ovh").put("cached", false)
            }
        }

        // 4) YouTube captions/subtitles fallback via NewPipe
        val ytUrl = sourceUrl?.takeIf { "youtube.com" in it.lowercase() || "youtu.be" in it.lowercase() }
            ?: searchMedia("$cleanArtist $cleanTitle".trim(), "youtube", 1, 2).firstOrNull()?.sourceUrl
        if (!ytUrl.isNullOrBlank()) {
            fetchYoutubeCaptionsLyrics(ytUrl)?.let { return it }
        }

        throw IllegalStateException("Текст для этого трека пока не найден — вы можете вставить его вручную")
    }

    private fun cleanMetaForLyrics(s: String): String {
        val brRe = Regex("""\s*[\[(][^)\]]*(official|audio|video|lyrics|visualizer|remaster|explicit|slowed|reverb|speed up|feat\.?|ft\.?)[^)\]]*[\])]""", RegexOption.IGNORE_CASE)
        return brRe.replace(s, "")
            .replace("— Topic", "", ignoreCase = true)
            .replace("- Topic", "", ignoreCase = true)
            .replace(Regex("""\s+"""), " ")
            .trim()
    }

    private fun encParam(s: String): String = URLEncoder.encode(s, "UTF-8")
    private fun encPath(s: String): String = URLEncoder.encode(s, "UTF-8").replace("+", "%20")

    private fun fetchLrclibExact(title: String, artist: String, durationMs: Long): JSONObject? {
        if (title.isBlank() || artist.isBlank()) return null
        var url = "https://lrclib.net/api/get?track_name=${encParam(title)}&artist_name=${encParam(artist)}"
        if (durationMs > 0) url += "&duration=${maxOf(1L, durationMs / 1000L)}"
        return runCatching {
            val req = Request.Builder().url(url).header("User-Agent", "AmorikFM/2.2.0").build()
            http.newCall(req).execute().use { r ->
                if (!r.isSuccessful) null else lrclibJsonToResult(JSONObject(r.body?.string() ?: "{}"))
            }
        }.getOrNull()
    }

    private fun fetchLrclibSearch(url: String, wantTitle: String, wantArtist: String, durationMs: Long): JSONObject? {
        return runCatching {
            val req = Request.Builder().url(url).header("User-Agent", "AmorikFM/2.2.0").build()
            http.newCall(req).execute().use { r ->
                if (!r.isSuccessful) return@use null
                val arr = JSONArray(r.body?.string() ?: "[]")
                val wt = wantTitle.lowercase()
                val wa = wantArtist.lowercase()
                var bestScore = -999
                var bestObj: JSONObject? = null
                for (i in 0 until arr.length()) {
                    val it = arr.optJSONObject(i) ?: continue
                    val sync = it.optString("syncedLyrics", "").trim()
                    val plain = it.optString("plainLyrics", "").trim()
                    if (sync.isEmpty() && plain.isEmpty()) continue
                    val tn = it.optString("trackName", "").lowercase()
                    val an = it.optString("artistName", "").lowercase()
                    var sc = 0
                    if (tn == wt) sc += 60 else if (tn.contains(wt) || wt.contains(tn)) sc += 30
                    if (wa.isNotEmpty() && (an == wa || an.contains(wa) || wa.contains(an))) sc += 45
                    if (sync.isNotEmpty()) sc += 20
                    if (durationMs > 0) {
                        val dSec = it.optDouble("duration", 0.0)
                        if (dSec > 0) {
                            val diff = kotlin.math.abs((durationMs / 1000.0) - dSec)
                            if (diff <= 5.0) sc += 25 else if (diff > 40.0) sc -= 25
                        }
                    }
                    if (sc > bestScore) {
                        bestScore = sc
                        bestObj = it
                    }
                }
                if (bestScore >= 20 && bestObj != null) lrclibJsonToResult(bestObj) else null
            }
        }.getOrNull()
    }

    private fun lrclibJsonToResult(item: JSONObject): JSONObject? {
        val synced = item.optString("syncedLyrics", "").trim().takeIf { it.isNotEmpty() && !item.isNull("syncedLyrics") }
        val plainRaw = item.optString("plainLyrics", "").trim().takeIf { it.isNotEmpty() && !item.isNull("plainLyrics") }
            ?: synced?.let { stripLrcTimestamps(it) }
        val plain = plainRaw ?: return null
        return JSONObject()
            .put("lyrics", plain)
            .put("synced_lyrics", synced ?: JSONObject.NULL)
            .put("source", "LRCLIB")
            .put("cached", false)
    }

    private fun stripLrcTimestamps(lrc: String): String {
        val re = Regex("""^\s*\[[^\]]+]\s*""")
        return lrc.lines().joinToString("\n") { re.replace(it, "").trim() }.trim()
    }

    private fun fetchYoutubeCaptionsLyrics(ytUrl: String): JSONObject? {
        return runCatching {
            val ex = ServiceList.YouTube.getStreamExtractor(ytUrl)
            ex.fetchPage()
            val subs = ex.getSubtitles(MediaFormat.VTT) ?: emptyList()
            if (subs.isEmpty()) return@runCatching null
            val picked = subs.firstOrNull { it.languageTag.startsWith("ru", true) }
                ?: subs.firstOrNull { it.languageTag.startsWith("en", true) }
                ?: subs.first()
            val subUrl = picked.content
            if (subUrl.isNullOrBlank()) return@runCatching null
            val req = Request.Builder().url(subUrl).header("User-Agent", OkHttpDownloader.USER_AGENT).build()
            val vttRaw = http.newCall(req).execute().use { r -> if (r.isSuccessful) r.body?.string() else null }
                ?: return@runCatching null
            parseVttToLyrics(vttRaw)
        }.getOrNull()
    }

    private fun formatVttTsToLrc(tsRaw: String): Pair<String, Double> {
        val s = tsRaw.trim().split(Regex("\\s+")).firstOrNull()?.replace(',', '.') ?: "00:00.000"
        val parts = s.split(":")
        val (m, secStr) = when (parts.size) {
            3 -> ((parts[0].toLongOrNull() ?: 0L) * 60 + (parts[1].toLongOrNull() ?: 0L)) to parts[2]
            2 -> (parts[0].toLongOrNull() ?: 0L) to parts[1]
            else -> 0L to "00.00"
        }
        val secF = secStr.toDoubleOrNull() ?: 0.0
        val total = m * 60.0 + secF
        val lrc = String.format(java.util.Locale.US, "%02d:%05.2f", m, secF.coerceIn(0.0, 59.99))
        return lrc to total
    }

    private fun parseVttToLyrics(vtt: String): JSONObject? {
        val inlineWordRe = Regex("""<(\d{1,2}:\d{2}(?::\d{2})?[.,]\d{2,3})>""")
        val tagRe = Regex("""<[^>]+>""")
        val synced = mutableListOf<String>()
        val plain = mutableListOf<String>()
        var curSpan: Triple<Pair<String, Double>, Pair<String, Double>, Boolean>? = null
        var lastEnd: Pair<String, Double>? = null
        for (raw in vtt.lines()) {
            val ln = raw.trim()
            if (ln.isEmpty() || ln.startsWith("WEBVTT") || ln.startsWith("Kind:") || ln.startsWith("Language:")) continue
            if ("-->" in ln) {
                val sPart = formatVttTsToLrc(ln.substringBefore("-->"))
                val ePart = formatVttTsToLrc(ln.substringAfter("-->"))
                curSpan = Triple(sPart, ePart, true)
                continue
            }
            if (ln.all { it.isDigit() }) continue
            val plainClean = tagRe.replace(ln, "").split(Regex("\\s+")).joinToString(" ").trim()
            if (plainClean.isEmpty() || plain.lastOrNull() == plainClean) continue
            curSpan?.let { (sPart, ePart, _) ->
                lastEnd?.let { prev ->
                    if (sPart.second - prev.second > 0.35) synced.add("[${prev.first}]")
                }
                val withWords = inlineWordRe.replace(ln) { m ->
                    val (wlrc, _) = formatVttTsToLrc(m.groupValues[1])
                    " <<$wlrc>> "
                }
                val enh = tagRe.replace(withWords, "")
                    .replace("<<", "<")
                    .replace(">>", ">")
                    .split(Regex("\\s+"))
                    .joinToString(" ")
                    .trim()
                val body = if ("<" in enh) enh else plainClean
                synced.add("[${sPart.first}] $body")
                lastEnd = if (ePart.second > sPart.second + 0.25) ePart else null
                curSpan = null
            }
            plain.add(plainClean)
        }
        lastEnd?.let { synced.add("[${it.first}]") }
        if (plain.isEmpty()) return null
        return JSONObject()
            .put("lyrics", plain.joinToString("\n"))
            .put("synced_lyrics", if (synced.isEmpty()) JSONObject.NULL else synced.joinToString("\n"))
            .put("source", "Субтитры YouTube")
            .put("cached", false)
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
