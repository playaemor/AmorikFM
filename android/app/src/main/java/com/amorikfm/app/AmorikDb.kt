package com.amorikfm.app

import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.time.Instant

class AmorikDb(
    private val context: Context,
    private val settings: SettingsStore
) : SQLiteOpenHelper(context, File(settings.dataDir, "library.db").absolutePath, null, 1) {

    override fun onConfigure(db: SQLiteDatabase) {
        super.onConfigure(db)
        db.setForeignKeyConstraintsEnabled(true)
    }

    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL(
            """
            CREATE TABLE IF NOT EXISTS playlists (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                author TEXT NOT NULL DEFAULT 'Вы',
                kind TEXT NOT NULL DEFAULT 'playlist',
                release_year TEXT,
                cover_file TEXT,
                cover_remote_url TEXT,
                spotify_id TEXT,
                is_pinned INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
            )
            """.trimIndent()
        )
        db.execSQL(
            """
            CREATE TABLE IF NOT EXISTS tracks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                artist TEXT NOT NULL,
                duration_ms INTEGER NOT NULL DEFAULT 0,
                source_type TEXT NOT NULL,
                source_url TEXT,
                source_id TEXT,
                source_title TEXT,
                spotify_id TEXT,
                spotify_uri TEXT,
                cover_file TEXT,
                cover_remote_url TEXT,
                audio_file TEXT,
                audio_mime TEXT,
                video_file TEXT,
                video_has_clip INTEGER,
                accent_color TEXT,
                is_explicit INTEGER NOT NULL DEFAULT 0,
                is_liked INTEGER NOT NULL DEFAULT 0,
                play_count INTEGER NOT NULL DEFAULT 0,
                listened_ms INTEGER NOT NULL DEFAULT 0,
                last_played_at TEXT,
                added_at TEXT NOT NULL,
                lyrics TEXT,
                lyrics_synced TEXT
            )
            """.trimIndent()
        )
        db.execSQL(
            """
            CREATE TABLE IF NOT EXISTS playlist_tracks (
                playlist_id INTEGER NOT NULL,
                track_id INTEGER NOT NULL,
                position INTEGER NOT NULL,
                added_at TEXT NOT NULL,
                PRIMARY KEY (playlist_id, track_id),
                FOREIGN KEY (playlist_id) REFERENCES playlists(id) ON DELETE CASCADE,
                FOREIGN KEY (track_id) REFERENCES tracks(id) ON DELETE CASCADE
            )
            """.trimIndent()
        )
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_tracks_source_url ON tracks(source_url)")
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_tracks_spotify_id ON tracks(spotify_id)")
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_tracks_source ON tracks(source_type, source_id)")
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_pt_order ON playlist_tracks(playlist_id, position)")
    }

    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) {
        ensureCompatColumns(db)
    }

    override fun onOpen(db: SQLiteDatabase) {
        super.onOpen(db)
        ensureCompatColumns(db)
    }

    private fun ensureCompatColumns(db: SQLiteDatabase) {
        val trackCols = mutableSetOf<String>()
        db.rawQuery("PRAGMA table_info(tracks)", null).use { c ->
            while (c.moveToNext()) trackCols.add(c.getString(c.getColumnIndexOrThrow("name")))
        }
        if ("cover_remote_url" !in trackCols) db.execSQL("ALTER TABLE tracks ADD COLUMN cover_remote_url TEXT")
        if ("video_file" !in trackCols) db.execSQL("ALTER TABLE tracks ADD COLUMN video_file TEXT")
        if ("video_has_clip" !in trackCols) db.execSQL("ALTER TABLE tracks ADD COLUMN video_has_clip INTEGER")
        if ("spotify_uri" !in trackCols) db.execSQL("ALTER TABLE tracks ADD COLUMN spotify_uri TEXT")
        if ("lyrics" !in trackCols) db.execSQL("ALTER TABLE tracks ADD COLUMN lyrics TEXT")
        if ("lyrics_synced" !in trackCols) db.execSQL("ALTER TABLE tracks ADD COLUMN lyrics_synced TEXT")
        if ("listened_ms" !in trackCols) db.execSQL("ALTER TABLE tracks ADD COLUMN listened_ms INTEGER NOT NULL DEFAULT 0")
        if ("loudness_db" !in trackCols) db.execSQL("ALTER TABLE tracks ADD COLUMN loudness_db REAL")
        if ("album" !in trackCols) db.execSQL("ALTER TABLE tracks ADD COLUMN album TEXT")

        val plCols = mutableSetOf<String>()
        db.rawQuery("PRAGMA table_info(playlists)", null).use { c ->
            while (c.moveToNext()) plCols.add(c.getString(c.getColumnIndexOrThrow("name")))
        }
        if ("cover_remote_url" !in plCols) db.execSQL("ALTER TABLE playlists ADD COLUMN cover_remote_url TEXT")
        if ("spotify_id" !in plCols) db.execSQL("ALTER TABLE playlists ADD COLUMN spotify_id TEXT")
        if ("is_pinned" !in plCols) db.execSQL("ALTER TABLE playlists ADD COLUMN is_pinned INTEGER NOT NULL DEFAULT 0")
        if ("kind" !in plCols) db.execSQL("ALTER TABLE playlists ADD COLUMN kind TEXT NOT NULL DEFAULT 'playlist'")
        if ("release_year" !in plCols) db.execSQL("ALTER TABLE playlists ADD COLUMN release_year TEXT")
        runCatching {
            db.execSQL("UPDATE playlists SET description = '' WHERE description LIKE 'Импортировано (%)' OR description LIKE '%(spotify_import)%'")
            db.execSQL("CREATE INDEX IF NOT EXISTS idx_tracks_source_url ON tracks(source_url)")
            db.execSQL("CREATE INDEX IF NOT EXISTS idx_tracks_spotify_id ON tracks(spotify_id)")
            db.execSQL("CREATE INDEX IF NOT EXISTS idx_tracks_source ON tracks(source_type, source_id)")
            db.execSQL("CREATE INDEX IF NOT EXISTS idx_pt_order ON playlist_tracks(playlist_id, position)")
        }
    }

    private fun utcNow(): String = Instant.now().toString()

    @Synchronized
    fun ensureSeeded() {
        val wdb = writableDatabase
        val countCur = wdb.rawQuery("SELECT COUNT(*) FROM playlists", null)
        val hasPl = countCur.use { it.moveToFirst() && it.getInt(0) > 0 }
        if (hasPl) return

        runCatching {
            val seedCovers = context.assets.list("seed/covers") ?: emptyArray()
            for (name in seedCovers) {
                val out = File(settings.coversDir, name)
                if (!out.exists()) {
                    context.assets.open("seed/covers/$name").use { inp ->
                        out.outputStream().use { inp.copyTo(it) }
                    }
                }
            }
        }

        val seedText = runCatching {
            context.assets.open("seed/spotify_seed.json").bufferedReader(Charsets.UTF_8).use { it.readText() }
        }.getOrNull() ?: return

        val root = JSONObject(seedText)
        val pl = root.optJSONObject("playlist") ?: JSONObject()
        val now = utcNow()

        wdb.beginTransaction()
        try {
            val plVals = ContentValues().apply {
                put("name", pl.optString("name", "самый крутой в садике"))
                put("description", "Сохранено из Spotify")
                put("author", pl.optString("author", "аморик"))
                if (pl.has("cover_file") && !pl.isNull("cover_file")) {
                    put("cover_file", pl.optString("cover_file"))
                }
                if (pl.has("spotify_id") && !pl.isNull("spotify_id")) {
                    put("spotify_id", pl.optString("spotify_id"))
                }
                put("is_pinned", 1)
                put("created_at", now)
            }
            val plId = wdb.insert("playlists", null, plVals)
            val tracksArr = root.optJSONArray("tracks") ?: JSONArray()
            for (i in 0 until tracksArr.length()) {
                val t = tracksArr.getJSONObject(i)
                val trVals = ContentValues().apply {
                    put("title", t.optString("title", "Трек"))
                    put("artist", t.optString("artist", ""))
                    put("duration_ms", t.optLong("duration_ms", 0L))
                    put("source_type", "spotify_seed")
                    if (t.has("spotify_id") && !t.isNull("spotify_id")) put("spotify_id", t.optString("spotify_id"))
                    if (t.has("spotify_uri") && !t.isNull("spotify_uri")) put("spotify_uri", t.optString("spotify_uri"))
                    if (t.has("cover_file") && !t.isNull("cover_file")) put("cover_file", t.optString("cover_file"))
                    if (t.has("accent_color") && !t.isNull("accent_color")) put("accent_color", t.optString("accent_color"))
                    put("is_explicit", if (t.optBoolean("is_explicit", false)) 1 else 0)
                    put("added_at", now)
                }
                val tid = wdb.insert("tracks", null, trVals)
                val ptVals = ContentValues().apply {
                    put("playlist_id", plId)
                    put("track_id", tid)
                    put("position", i)
                    put("added_at", now)
                }
                wdb.insert("playlist_tracks", null, ptVals)
            }
            wdb.setTransactionSuccessful()
        } finally {
            wdb.endTransaction()
        }
    }

    private fun canonicalSourceType(rawSource: String, srcUrl: String?): String {
        val low = (srcUrl ?: "").trim().lowercase()
        return when {
            "soundcloud.com" in low || "sndcdn.com" in low -> "soundcloud"
            "youtube.com" in low || "youtu.be" in low -> "youtube"
            "music.yandex." in low -> "yandex_import"
            "bandcamp.com" in low -> "bandcamp"
            else -> rawSource
        }
    }

    private fun trackFromCursor(c: Cursor, posCol: Boolean = false): JSONObject {
        val id = c.getLong(c.getColumnIndexOrThrow("id"))
        val af = c.getString(c.getColumnIndexOrThrow("audio_file"))
        val vf = c.getString(c.getColumnIndexOrThrow("video_file"))
        val cf = c.getString(c.getColumnIndexOrThrow("cover_file"))
        val cru = c.getString(c.getColumnIndexOrThrow("cover_remote_url"))
        val rawSrcUrl = c.getStringOrNull("source_url")
        val rawSrcType = c.getString(c.getColumnIndexOrThrow("source_type"))
        val srcType = canonicalSourceType(rawSrcType, rawSrcUrl)
        val isCached = !af.isNullOrBlank() && File(settings.audioDir, af).isFile
        val isVideoCached = srcType == "youtube" && !vf.isNullOrBlank() && File(settings.videoDir, vf).isFile
        val coverUrl: Any = when {
            !cf.isNullOrBlank() && File(settings.coversDir, cf).isFile -> "/api/covers/$cf"
            !cru.isNullOrBlank() -> cru
            else -> JSONObject.NULL
        }
        val vhIdx = c.getColumnIndexOrThrow("video_has_clip")
        val hasVideo: Any = if (srcType != "youtube") false else if (c.isNull(vhIdx)) JSONObject.NULL else (c.getInt(vhIdx) == 1)
        val lp = c.getStringOrNull("lyrics")
        val ls = c.getStringOrNull("lyrics_synced")
        val hasLyrics = !lp.isNullOrBlank() || !ls.isNullOrBlank()
        val lIdx = c.getColumnIndex("loudness_db")
        val loudnessDb: Double? = if (lIdx >= 0 && !c.isNull(lIdx)) c.getDouble(lIdx) else null
        val loudnessGain = loudnessDbToGain(loudnessDb)

        val obj = JSONObject()
            .put("id", id)
            .put("title", c.getString(c.getColumnIndexOrThrow("title")))
            .put("artist", c.getString(c.getColumnIndexOrThrow("artist")))
            .put("album", c.getStringOrNull("album") ?: JSONObject.NULL)
            .put("duration_ms", c.getLong(c.getColumnIndexOrThrow("duration_ms")))
            .put("source_type", srcType)
            .put("source_url", rawSrcUrl ?: JSONObject.NULL)
            .put("source_id", c.getStringOrNull("source_id") ?: JSONObject.NULL)
            .put("source_title", c.getStringOrNull("source_title") ?: JSONObject.NULL)
            .put("spotify_id", c.getStringOrNull("spotify_id") ?: JSONObject.NULL)
            .put("spotify_uri", c.getStringOrNull("spotify_uri") ?: JSONObject.NULL)
            .put("cover_url", coverUrl)
            .put("cover_remote_url", cru ?: JSONObject.NULL)
            .put("is_cached", isCached)
            .put("is_video_cached", isVideoCached)
            .put("audio_file", if (isCached) af else JSONObject.NULL)
            .put("audio_mime", c.getStringOrNull("audio_mime") ?: JSONObject.NULL)
            .put("stream_url", "/api/tracks/$id/stream")
            .put("video_file", if (isVideoCached) vf else JSONObject.NULL)
            .put("has_video", hasVideo)
            .put("loudness_db", loudnessDb ?: JSONObject.NULL)
            .put("loudness_gain", loudnessGain)
            .put("accent_color", c.getStringOrNull("accent_color") ?: JSONObject.NULL)
            .put("is_explicit", c.getInt(c.getColumnIndexOrThrow("is_explicit")) == 1)
            .put("is_liked", c.getInt(c.getColumnIndexOrThrow("is_liked")) == 1)
            .put("play_count", c.getLong(c.getColumnIndexOrThrow("play_count")))
            .put("listened_ms", c.getColumnIndex("listened_ms").let { if (it >= 0 && !c.isNull(it)) c.getLong(it) else 0L })
            .put("last_played_at", c.getStringOrNull("last_played_at") ?: JSONObject.NULL)
            .put("added_at", c.getString(c.getColumnIndexOrThrow("added_at")))
            .put("has_lyrics", hasLyrics)
        if (posCol) {
            obj.put("position", c.getLong(c.getColumnIndexOrThrow("position")))
        }
        return obj
    }

    private fun Cursor.getStringOrNull(col: String): String? {
        val idx = getColumnIndex(col)
        return if (idx < 0 || isNull(idx)) null else getString(idx)
    }

    private fun playlistFromCursor(c: Cursor, withTracks: Boolean): JSONObject {
        val id = c.getLong(c.getColumnIndexOrThrow("id"))
        val cf = c.getStringOrNull("cover_file")
        val cru = c.getStringOrNull("cover_remote_url")
        val coverUrl: Any = when {
            !cf.isNullOrBlank() && File(settings.coversDir, cf).isFile -> "/api/covers/$cf"
            !cru.isNullOrBlank() -> cru
            else -> JSONObject.NULL
        }
        val tracks = getPlaylistTracks(id)
        var cachedCount = 0
        var totalDur = 0L
        for (i in 0 until tracks.length()) {
            val t = tracks.getJSONObject(i)
            if (t.optBoolean("is_cached")) cachedCount++
            totalDur += t.optLong("duration_ms", 0L)
        }
        val obj = JSONObject()
            .put("id", id)
            .put("name", c.getString(c.getColumnIndexOrThrow("name")))
            .put("description", c.getString(c.getColumnIndexOrThrow("description")))
            .put("author", c.getString(c.getColumnIndexOrThrow("author")))
            .put("kind", if (c.getStringOrNull("kind") == "album") "album" else "playlist")
            .put("release_year", c.getStringOrNull("release_year") ?: JSONObject.NULL)
            .put("cover_url", coverUrl)
            .put("cover_remote_url", cru ?: JSONObject.NULL)
            .put("spotify_id", c.getStringOrNull("spotify_id") ?: JSONObject.NULL)
            .put("is_pinned", c.getInt(c.getColumnIndexOrThrow("is_pinned")) == 1)
            .put("track_count", tracks.length())
            .put("cached_count", cachedCount)
            .put("total_duration_ms", totalDur)
            .put("created_at", c.getString(c.getColumnIndexOrThrow("created_at")))
        if (withTracks) {
            obj.put("tracks", tracks)
        }
        return obj
    }

    @Synchronized
    fun listPlaylists(): JSONArray {
        val out = JSONArray()
        readableDatabase.rawQuery("SELECT * FROM playlists ORDER BY is_pinned DESC, id ASC", null).use { c ->
            while (c.moveToNext()) {
                out.put(playlistFromCursor(c, false))
            }
        }
        return out
    }

    @Synchronized
    fun getPlaylist(id: Long): JSONObject? {
        readableDatabase.rawQuery("SELECT * FROM playlists WHERE id = ?", arrayOf(id.toString())).use { c ->
            return if (c.moveToFirst()) playlistFromCursor(c, true) else null
        }
    }

    @Synchronized
    fun createPlaylist(
        name: String,
        description: String = "",
        author: String = "Вы",
        coverFile: String? = null,
        spotifyId: String? = null,
        isPinned: Boolean = false,
        kind: String = "playlist",
        releaseYear: String? = null
    ): JSONObject {
        val vals = ContentValues().apply {
            put("name", name.trim())
            put("description", description.trim())
            put("author", author.trim().ifEmpty { "Вы" })
            put("kind", if (kind.trim() == "album") "album" else "playlist")
            if (!releaseYear.isNullOrBlank()) put("release_year", releaseYear.trim())
            if (!coverFile.isNullOrBlank()) put("cover_file", coverFile)
            if (!spotifyId.isNullOrBlank()) put("spotify_id", spotifyId)
            put("is_pinned", if (isPinned) 1 else 0)
            put("created_at", utcNow())
        }
        val id = writableDatabase.insert("playlists", null, vals)
        return getPlaylist(id)!!
    }

    @Synchronized
    fun updatePlaylist(
        id: Long,
        name: String?,
        description: String?,
        coverFile: String?,
        kind: String? = null,
        author: String? = null
    ): JSONObject? {
        val vals = ContentValues()
        if (name != null && name.isNotBlank()) vals.put("name", name.trim())
        if (description != null) vals.put("description", description.trim())
        if (coverFile != null) vals.put("cover_file", coverFile)
        if (kind != null) vals.put("kind", if (kind.trim() == "album") "album" else "playlist")
        if (author != null) vals.put("author", author.trim().ifEmpty { "Вы" })
        if (vals.size() > 0) {
            writableDatabase.update("playlists", vals, "id = ?", arrayOf(id.toString()))
        }
        return getPlaylist(id)
    }

    @Synchronized
    fun deletePlaylist(id: Long): Boolean {
        val deleted = writableDatabase.delete("playlists", "id = ?", arrayOf(id.toString()))
        return deleted > 0
    }

    @Synchronized
    fun getPlaylistTracks(playlistId: Long): JSONArray {
        val out = JSONArray()
        readableDatabase.rawQuery(
            """
            SELECT t.*, pt.position AS position
            FROM tracks t
            JOIN playlist_tracks pt ON pt.track_id = t.id
            WHERE pt.playlist_id = ?
            ORDER BY pt.position ASC, t.id ASC
            """.trimIndent(),
            arrayOf(playlistId.toString())
        ).use { c ->
            while (c.moveToNext()) out.put(trackFromCursor(c, true))
        }
        return out
    }

    @Synchronized
    fun addTrackToPlaylist(playlistId: Long, trackId: Long): Boolean {
        readableDatabase.rawQuery(
            "SELECT 1 FROM playlist_tracks WHERE playlist_id = ? AND track_id = ?",
            arrayOf(playlistId.toString(), trackId.toString())
        ).use { c ->
            if (c.moveToFirst()) return false
        }
        val nextPos = readableDatabase.rawQuery(
            "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_tracks WHERE playlist_id = ?",
            arrayOf(playlistId.toString())
        ).use { c -> if (c.moveToFirst()) c.getLong(0) else 0L }

        val vals = ContentValues().apply {
            put("playlist_id", playlistId)
            put("track_id", trackId)
            put("position", nextPos)
            put("added_at", utcNow())
        }
        writableDatabase.insert("playlist_tracks", null, vals)
        return true
    }

    @Synchronized
    fun removeTrackFromPlaylist(playlistId: Long, trackId: Long) {
        writableDatabase.delete(
            "playlist_tracks",
            "playlist_id = ? AND track_id = ?",
            arrayOf(playlistId.toString(), trackId.toString())
        )
    }

    @Synchronized
    fun reorderPlaylist(playlistId: Long, trackIds: List<Long>) {
        val wdb = writableDatabase
        wdb.beginTransaction()
        try {
            trackIds.forEachIndexed { idx, tid ->
                val cv = ContentValues().apply { put("position", idx) }
                wdb.update("playlist_tracks", cv, "playlist_id = ? AND track_id = ?", arrayOf(playlistId.toString(), tid.toString()))
            }
            wdb.setTransactionSuccessful()
        } finally {
            wdb.endTransaction()
        }
    }

    @Synchronized
    fun listTracks(likedOnly: Boolean = false, query: String = ""): JSONArray {
        val sql = StringBuilder("SELECT * FROM tracks WHERE 1=1")
        val args = mutableListOf<String>()
        if (likedOnly) sql.append(" AND is_liked = 1")
        if (query.isNotBlank()) {
            sql.append(" AND (LOWER(title) LIKE ? OR LOWER(artist) LIKE ?)")
            val p = "%${query.trim().lowercase()}%"
            args.add(p)
            args.add(p)
        }
        sql.append(" ORDER BY id DESC")
        val out = JSONArray()
        readableDatabase.rawQuery(sql.toString(), args.toTypedArray()).use { c ->
            while (c.moveToNext()) out.put(trackFromCursor(c, false))
        }
        return out
    }

    @Synchronized
    fun getTrack(id: Long): JSONObject? {
        readableDatabase.rawQuery("SELECT * FROM tracks WHERE id = ?", arrayOf(id.toString())).use { c ->
            return if (c.moveToFirst()) trackFromCursor(c, false) else null
        }
    }

    @Synchronized
    fun createOrFindTrack(
        title: String,
        artist: String,
        durationMs: Long,
        sourceType: String,
        sourceUrl: String?,
        sourceId: String?,
        sourceTitle: String?,
        coverFile: String?,
        coverRemoteUrl: String?,
        spotifyId: String?,
        spotifyUri: String? = null
    ): JSONObject {
        if (!sourceUrl.isNullOrBlank()) {
            readableDatabase.rawQuery("SELECT * FROM tracks WHERE source_url = ?", arrayOf(sourceUrl)).use { c ->
                if (c.moveToFirst()) return trackFromCursor(c, false)
            }
        }
        if (!sourceId.isNullOrBlank() && (sourceType == "youtube" || sourceType == "soundcloud" || sourceType == "yandex_import")) {
            readableDatabase.rawQuery("SELECT * FROM tracks WHERE source_type = ? AND source_id = ?", arrayOf(sourceType, sourceId)).use { c ->
                if (c.moveToFirst()) return trackFromCursor(c, false)
            }
        }
        if (!spotifyId.isNullOrBlank()) {
            readableDatabase.rawQuery("SELECT * FROM tracks WHERE spotify_id = ?", arrayOf(spotifyId)).use { c ->
                if (c.moveToFirst()) return trackFromCursor(c, false)
            }
        }
        val vals = ContentValues().apply {
            put("title", title.trim())
            put("artist", artist.trim())
            put("duration_ms", durationMs)
            put("source_type", sourceType)
            if (!sourceUrl.isNullOrBlank()) put("source_url", sourceUrl)
            if (!sourceId.isNullOrBlank()) put("source_id", sourceId)
            if (!sourceTitle.isNullOrBlank()) put("source_title", sourceTitle)
            if (!coverFile.isNullOrBlank()) put("cover_file", coverFile)
            if (!coverRemoteUrl.isNullOrBlank()) put("cover_remote_url", coverRemoteUrl)
            if (!spotifyId.isNullOrBlank()) put("spotify_id", spotifyId)
            if (!spotifyUri.isNullOrBlank()) put("spotify_uri", spotifyUri)
            put("added_at", utcNow())
        }
        val id = writableDatabase.insert("tracks", null, vals)
        return getTrack(id)!!
    }

    @Synchronized
    fun bulkImportTracksToPlaylist(playlistId: Long?, entries: List<MediaItem>): JSONArray {
        val out = JSONArray()
        if (entries.isEmpty()) return out
        val wdb = writableDatabase
        val now = utcNow()
        wdb.beginTransaction()
        try {
            var nextPos = if (playlistId != null) {
                wdb.rawQuery(
                    "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_tracks WHERE playlist_id = ?",
                    arrayOf(playlistId.toString())
                ).use { c -> if (c.moveToFirst()) c.getLong(0) else 0L }
            } else 0L

            for (entry in entries) {
                var tid: Long? = null
                if (!entry.sourceUrl.isNullOrBlank()) {
                    wdb.rawQuery("SELECT id FROM tracks WHERE source_url = ?", arrayOf(entry.sourceUrl)).use { c ->
                        if (c.moveToFirst()) tid = c.getLong(0)
                    }
                }
                if (tid == null && entry.sourceId.isNotEmpty() && (entry.platform == "youtube" || entry.platform == "soundcloud" || entry.platform == "yandex_import")) {
                    wdb.rawQuery("SELECT id FROM tracks WHERE source_type = ? AND source_id = ?", arrayOf(entry.platform, entry.sourceId)).use { c ->
                        if (c.moveToFirst()) tid = c.getLong(0)
                    }
                }
                if (tid == null && !entry.spotifyId.isNullOrBlank()) {
                    wdb.rawQuery("SELECT id FROM tracks WHERE spotify_id = ?", arrayOf(entry.spotifyId)).use { c ->
                        if (c.moveToFirst()) tid = c.getLong(0)
                    }
                }
                val finalTid = tid ?: run {
                    val vals = ContentValues().apply {
                        put("title", entry.title.trim().ifEmpty { "Без названия" })
                        put("artist", entry.artist.trim().ifEmpty { "Неизвестный исполнитель" })
                        put("duration_ms", entry.durationMs.coerceAtLeast(0L))
                        put("source_type", entry.platform)
                        if (!entry.sourceUrl.isNullOrBlank()) put("source_url", entry.sourceUrl)
                        if (entry.sourceId.isNotEmpty()) put("source_id", entry.sourceId)
                        if (entry.sourceTitle.isNotEmpty()) put("source_title", entry.sourceTitle)
                        if (!entry.thumbnail.isNullOrBlank()) put("cover_remote_url", entry.thumbnail)
                        if (!entry.spotifyId.isNullOrBlank()) put("spotify_id", entry.spotifyId)
                        put("added_at", now)
                    }
                    wdb.insert("tracks", null, vals)
                }
                if (tid != null && !entry.thumbnail.isNullOrBlank()) {
                    wdb.execSQL(
                        "UPDATE tracks SET cover_remote_url = COALESCE(cover_remote_url, ?) WHERE id = ?",
                        arrayOf(entry.thumbnail, finalTid)
                    )
                }
                if (playlistId != null) {
                    val ptVals = ContentValues().apply {
                        put("playlist_id", playlistId)
                        put("track_id", finalTid)
                        put("position", nextPos)
                        put("added_at", now)
                    }
                    val rowId = wdb.insertWithOnConflict("playlist_tracks", null, ptVals, SQLiteDatabase.CONFLICT_IGNORE)
                    if (rowId >= 0) nextPos++
                }
                out.put(
                    JSONObject()
                        .put("id", finalTid)
                        .put("title", entry.title)
                        .put("artist", entry.artist)
                        .put("is_cached", false)
                )
            }
            wdb.setTransactionSuccessful()
        } finally {
            wdb.endTransaction()
        }
        return out
    }

    @Synchronized
    fun updateTrackMedia(
        id: Long,
        sourceUrl: String? = null,
        sourceId: String? = null,
        sourceTitle: String? = null,
        coverFile: String? = null,
        audioFile: String? = null,
        audioMime: String? = null,
        videoFile: String? = null,
        videoHasClip: Boolean? = null,
        durationMs: Long? = null,
        clearAudio: Boolean = false,
        clearVideo: Boolean = false
    ): JSONObject? {
        val cv = ContentValues()
        if (sourceUrl != null) {
            cv.put("source_url", sourceUrl)
            val canon = canonicalSourceType("", sourceUrl)
            if (canon.isNotBlank()) {
                cv.put("source_type", canon)
                if (canon != "youtube") {
                    cv.putNull("video_file")
                    cv.putNull("video_has_clip")
                }
            }
        }
        if (sourceId != null) cv.put("source_id", sourceId)
        if (sourceTitle != null) cv.put("source_title", sourceTitle)
        if (coverFile != null) cv.put("cover_file", coverFile)
        if (clearAudio) {
            cv.putNull("audio_file")
            cv.putNull("audio_mime")
        } else if (audioFile != null) {
            cv.put("audio_file", audioFile)
            if (audioMime != null) cv.put("audio_mime", audioMime)
        }
        if (clearVideo) {
            cv.putNull("video_file")
            cv.putNull("video_has_clip")
        } else {
            if (videoFile != null) cv.put("video_file", videoFile)
            if (videoHasClip != null) cv.put("video_has_clip", if (videoHasClip) 1 else 0)
        }
        if (durationMs != null && durationMs > 0) cv.put("duration_ms", durationMs)
        if (cv.size() > 0) writableDatabase.update("tracks", cv, "id = ?", arrayOf(id.toString()))
        return getTrack(id)
    }

    @Synchronized
    fun updateTrackMeta(id: Long, title: String?, artist: String?): JSONObject? {
        val cv = ContentValues()
        if (title != null && title.isNotBlank()) cv.put("title", title.trim())
        if (artist != null) cv.put("artist", artist.trim())
        if (cv.size() > 0) writableDatabase.update("tracks", cv, "id = ?", arrayOf(id.toString()))
        return getTrack(id)
    }

    @Synchronized
    fun setTrackSourceType(id: Long, sourceType: String): JSONObject? {
        val curUrl = getTrack(id)?.let { if (it.isNull("source_url")) null else it.optString("source_url") }
        val finalType = canonicalSourceType(sourceType, curUrl)
        val cv = ContentValues().apply {
            put("source_type", finalType)
            if (finalType != "youtube") {
                putNull("video_file")
                putNull("video_has_clip")
            }
        }
        writableDatabase.update("tracks", cv, "id = ?", arrayOf(id.toString()))
        return getTrack(id)
    }

    @Synchronized
    fun getTrackLyrics(id: Long): Pair<String?, String?>? {
        readableDatabase.rawQuery("SELECT lyrics, lyrics_synced FROM tracks WHERE id = ?", arrayOf(id.toString())).use { c ->
            if (!c.moveToFirst()) return null
            val p = if (c.isNull(0)) null else c.getString(0)
            val s = if (c.isNull(1)) null else c.getString(1)
            return p to s
        }
    }

    @Synchronized
    fun saveTrackLyrics(id: Long, plain: String?, synced: String?): JSONObject? {
        val cv = ContentValues()
        val cleanPlain = plain?.trim()?.takeIf { it.isNotEmpty() }
        val cleanSync = synced?.trim()?.takeIf { it.isNotEmpty() }
        if (cleanPlain != null) cv.put("lyrics", cleanPlain) else cv.putNull("lyrics")
        if (cleanSync != null) cv.put("lyrics_synced", cleanSync) else cv.putNull("lyrics_synced")
        writableDatabase.update("tracks", cv, "id = ?", arrayOf(id.toString()))
        return getTrack(id)
    }

    @Synchronized
    fun toggleLike(id: Long, liked: Boolean?): JSONObject? {
        val cur = getTrack(id) ?: return null
        val target = liked ?: !cur.optBoolean("is_liked", false)
        val cv = ContentValues().apply { put("is_liked", if (target) 1 else 0) }
        writableDatabase.update("tracks", cv, "id = ?", arrayOf(id.toString()))
        return getTrack(id)
    }

    @Synchronized
    fun incrementPlayCount(id: Long): JSONObject? {
        writableDatabase.execSQL(
            "UPDATE tracks SET play_count = play_count + 1, last_played_at = ? WHERE id = ?",
            arrayOf(utcNow(), id)
        )
        return getTrack(id)
    }

    @Synchronized
    fun addListenMs(id: Long, deltaMs: Long): JSONObject? {
        val clamped = deltaMs.coerceIn(0L, 600_000L)
        if (clamped > 0L) {
            writableDatabase.execSQL(
                "UPDATE tracks SET listened_ms = COALESCE(listened_ms, 0) + ?, last_played_at = COALESCE(last_played_at, ?) WHERE id = ?",
                arrayOf(clamped, utcNow(), id)
            )
        }
        return getTrack(id)
    }

    @Synchronized
    fun getListeningStats(): JSONObject {
        val db = readableDatabase
        var totalPlays = 0L
        var playedTracks = 0L
        var totalTracks = 0L
        var totalListenedMs = 0L
        db.rawQuery(
            """
            SELECT
                COALESCE(SUM(COALESCE(play_count, 0)), 0),
                COALESCE(SUM(CASE WHEN COALESCE(play_count, 0) > 0 THEN 1 ELSE 0 END), 0),
                COUNT(*),
                COALESCE(SUM(
                    CASE
                        WHEN COALESCE(listened_ms, 0) > 0 THEN listened_ms
                        ELSE COALESCE(play_count, 0) * COALESCE(duration_ms, 0)
                    END
                ), 0)
            FROM tracks
            """.trimIndent(),
            null
        ).use { c ->
            if (c.moveToFirst()) {
                totalPlays = c.getLong(0)
                playedTracks = c.getLong(1)
                totalTracks = c.getLong(2)
                totalListenedMs = c.getLong(3)
            }
        }

        val topTracks = JSONArray()
        db.rawQuery(
            """
            SELECT * FROM tracks
            WHERE COALESCE(play_count, 0) > 0 OR COALESCE(listened_ms, 0) > 0
            ORDER BY COALESCE(play_count, 0) DESC, COALESCE(listened_ms, 0) DESC, COALESCE(last_played_at, '') DESC, id DESC
            LIMIT 25
            """.trimIndent(),
            null
        ).use { c ->
            while (c.moveToNext()) topTracks.put(trackFromCursor(c))
        }

        val recentTracks = JSONArray()
        db.rawQuery(
            """
            SELECT * FROM tracks
            WHERE last_played_at IS NOT NULL AND TRIM(last_played_at) != ''
            ORDER BY last_played_at DESC, id DESC
            LIMIT 12
            """.trimIndent(),
            null
        ).use { c ->
            while (c.moveToNext()) recentTracks.put(trackFromCursor(c))
        }

        val topArtists = JSONArray()
        db.rawQuery(
            """
            SELECT
                MIN(artist) AS artist_name,
                COALESCE(SUM(COALESCE(play_count, 0)), 0) AS plays,
                COALESCE(SUM(
                    CASE
                        WHEN COALESCE(listened_ms, 0) > 0 THEN listened_ms
                        ELSE COALESCE(play_count, 0) * COALESCE(duration_ms, 0)
                    END
                ), 0) AS total_ms,
                COUNT(*) AS tracks_cnt
            FROM tracks
            WHERE COALESCE(play_count, 0) > 0 OR COALESCE(listened_ms, 0) > 0
            GROUP BY LOWER(TRIM(artist))
            ORDER BY plays DESC, total_ms DESC, tracks_cnt DESC
            LIMIT 12
            """.trimIndent(),
            null
        ).use { c ->
            while (c.moveToNext()) {
                topArtists.put(
                    JSONObject()
                        .put("artist", c.getString(0) ?: "Неизвестный")
                        .put("play_count", c.getLong(1))
                        .put("listened_ms", c.getLong(2))
                        .put("track_count", c.getLong(3))
                )
            }
        }

        return JSONObject()
            .put("total_plays", totalPlays)
            .put("played_tracks", playedTracks)
            .put("total_tracks", totalTracks)
            .put("total_listened_ms", totalListenedMs)
            .put("top_tracks", topTracks)
            .put("recent_tracks", recentTracks)
            .put("top_artists", topArtists)
    }

    @Synchronized
    fun resetListeningStats() {
        writableDatabase.execSQL("UPDATE tracks SET play_count = 0, listened_ms = 0, last_played_at = NULL")
    }

    @Synchronized
    fun clearVideoFiles() {
        writableDatabase.execSQL("UPDATE tracks SET video_file = NULL")
    }

    fun loudnessDbToGain(dbVal: Double?): Double {
        if (dbVal == null || dbVal.isNaN() || dbVal.isInfinite()) return 1.0
        val clamped = (-dbVal).coerceIn(-15.0, 9.0)
        val g = Math.pow(10.0, clamped / 20.0)
        return kotlin.math.round(g * 1000.0) / 1000.0
    }

    @Synchronized
    fun setTrackLoudnessDb(id: Long, dbVal: Double) {
        if (dbVal.isNaN() || dbVal.isInfinite()) return
        val cv = ContentValues().apply { put("loudness_db", dbVal) }
        writableDatabase.update("tracks", cv, "id = ?", arrayOf(id.toString()))
    }

    @Synchronized
    fun listTopSeedArtists(limit: Int = 14): List<String> {
        val out = mutableListOf<String>()
        readableDatabase.rawQuery(
            """
            SELECT artist,
                   SUM(play_count * 3 + CASE WHEN is_liked = 1 THEN 5 ELSE 0 END + (listened_ms / 60000) + 1) AS weight
            FROM tracks
            WHERE TRIM(artist) != '' AND artist != 'Неизвестный исполнитель'
            GROUP BY LOWER(artist)
            ORDER BY weight DESC, MAX(id) DESC
            LIMIT ?
            """.trimIndent(),
            arrayOf(limit.coerceAtLeast(1).toString())
        ).use { c ->
            while (c.moveToNext()) out.add(c.getString(0))
        }
        return out
    }

    @Synchronized
    fun updateTrackCover(id: Long, coverFile: String?, coverRemoteUrl: String?): JSONObject? {
        val cv = ContentValues()
        if (!coverFile.isNullOrBlank()) cv.put("cover_file", coverFile)
        if (!coverRemoteUrl.isNullOrBlank()) cv.put("cover_remote_url", coverRemoteUrl)
        if (cv.size() > 0) writableDatabase.update("tracks", cv, "id = ?", arrayOf(id.toString()))
        return getTrack(id)
    }

    @Synchronized
    fun deleteTrack(id: Long): Boolean {
        val cur = getTrack(id)
        if (cur != null) {
            val af = cur.optString("audio_file", "")
            val vf = cur.optString("video_file", "")
            val cf = cur.optString("cover_file", "")
            if (af.isNotEmpty() && !cur.isNull("audio_file")) File(settings.audioDir, af).delete()
            if (vf.isNotEmpty() && !cur.isNull("video_file")) File(settings.videoDir, vf).delete()
            if (cf == "tr_$id.jpg" && !cur.isNull("cover_file")) File(settings.coversDir, cf).delete()
        }
        writableDatabase.delete("playlist_tracks", "track_id = ?", arrayOf(id.toString()))
        return writableDatabase.delete("tracks", "id = ?", arrayOf(id.toString())) > 0
    }

    private fun trackToProfileJson(t: JSONObject): JSONObject = JSONObject()
        .put("title", t.optString("title"))
        .put("artist", t.optString("artist"))
        .put("duration_ms", t.optLong("duration_ms", 0L))
        .put("source_type", t.optString("source_type"))
        .put("source_url", if (t.isNull("source_url")) JSONObject.NULL else t.optString("source_url"))
        .put("source_id", if (t.isNull("source_id")) JSONObject.NULL else t.optString("source_id"))
        .put("source_title", if (t.isNull("source_title")) JSONObject.NULL else t.optString("source_title"))
        .put("spotify_id", if (t.isNull("spotify_id")) JSONObject.NULL else t.optString("spotify_id"))
        .put("spotify_uri", if (t.isNull("spotify_uri")) JSONObject.NULL else t.optString("spotify_uri"))
        .put("cover_remote_url", if (t.isNull("cover_remote_url")) JSONObject.NULL else t.optString("cover_remote_url"))
        .put("is_explicit", t.optBoolean("is_explicit", false))
        .put("is_liked", t.optBoolean("is_liked", false))

    @Synchronized
    fun exportProfileSnapshot(theme: String?, customColors: JSONObject?): JSONObject {
        val pls = listPlaylists()
        val profPls = JSONArray()
        for (i in 0 until pls.length()) {
            val pl = pls.getJSONObject(i)
            val detail = getPlaylist(pl.getLong("id")) ?: continue
            val trs = detail.optJSONArray("tracks") ?: JSONArray()
            val profTrs = JSONArray()
            for (j in 0 until trs.length()) {
                profTrs.put(trackToProfileJson(trs.getJSONObject(j)))
            }
            profPls.put(
                JSONObject()
                    .put("name", detail.optString("name"))
                    .put("description", detail.optString("description"))
                    .put("author", detail.optString("author"))
                    .put("kind", detail.optString("kind", "playlist"))
                    .put("release_year", if (detail.isNull("release_year")) JSONObject.NULL else detail.optString("release_year"))
                    .put("spotify_id", if (detail.isNull("spotify_id")) JSONObject.NULL else detail.optString("spotify_id"))
                    .put("is_pinned", detail.optBoolean("is_pinned", false))
                    .put("cover_remote_url", if (detail.isNull("cover_remote_url")) JSONObject.NULL else detail.optString("cover_remote_url"))
                    .put("tracks", profTrs)
            )
        }
        val liked = listTracks(true, "")
        val profLiked = JSONArray()
        for (i in 0 until liked.length()) {
            profLiked.put(trackToProfileJson(liked.getJSONObject(i)))
        }
        return JSONObject()
            .put("app", "AmorikFM")
            .put("schema_version", 2)
            .put("updated_at", utcNow())
            .put("theme", theme ?: JSONObject.NULL)
            .put("custom_colors", customColors ?: JSONObject.NULL)
            .put("playlists", profPls)
            .put("liked_tracks", profLiked)
    }

    @Synchronized
    fun importProfileSnapshot(snap: JSONObject, replace: Boolean): Pair<Int, Int> {
        if (replace) {
            writableDatabase.execSQL("DELETE FROM playlist_tracks")
            writableDatabase.execSQL("DELETE FROM playlists")
            writableDatabase.execSQL("DELETE FROM tracks")
        }
        var addedPlaylists = 0
        var addedTracks = 0
        val existingPls = listPlaylists()
        val pls = snap.optJSONArray("playlists") ?: JSONArray()
        for (i in 0 until pls.length()) {
            val dp = pls.getJSONObject(i)
            val dName = dp.optString("name", "").trim()
            val dSp = if (dp.isNull("spotify_id")) null else dp.optString("spotify_id", "")
            var matchId: Long? = null
            for (j in 0 until existingPls.length()) {
                val ep = existingPls.getJSONObject(j)
                if (ep.optString("name").equals(dName, true) || (!dSp.isNullOrBlank() && ep.optString("spotify_id") == dSp)) {
                    matchId = ep.getLong("id")
                    break
                }
            }
            val plId = matchId ?: run {
                addedPlaylists++
                createPlaylist(
                    dName.ifEmpty { "Плейлист" },
                    dp.optString("description", ""),
                    dp.optString("author", "Вы"),
                    null,
                    dSp,
                    dp.optBoolean("is_pinned", false),
                    dp.optString("kind", "playlist"),
                    if (dp.isNull("release_year")) null else dp.optString("release_year")
                ).getLong("id")
            }

            val dTrs = dp.optJSONArray("tracks") ?: JSONArray()
            for (k in 0 until dTrs.length()) {
                val dt = dTrs.getJSONObject(k)
                val tr = createOrFindTrack(
                    dt.optString("title", "Трек"),
                    dt.optString("artist", ""),
                    dt.optLong("duration_ms", 0L),
                    dt.optString("source_type", "youtube"),
                    if (dt.isNull("source_url")) null else dt.optString("source_url"),
                    if (dt.isNull("source_id")) null else dt.optString("source_id"),
                    if (dt.isNull("source_title")) null else dt.optString("source_title"),
                    null,
                    if (dt.isNull("cover_remote_url")) null else dt.optString("cover_remote_url"),
                    if (dt.isNull("spotify_id")) null else dt.optString("spotify_id"),
                    if (dt.isNull("spotify_uri")) null else dt.optString("spotify_uri")
                )
                if (addTrackToPlaylist(plId, tr.getLong("id"))) addedTracks++
                if (dt.optBoolean("is_liked", false) && !tr.optBoolean("is_liked", false)) {
                    toggleLike(tr.getLong("id"), true)
                }
            }
        }
        val liked = snap.optJSONArray("liked_tracks") ?: JSONArray()
        for (i in 0 until liked.length()) {
            val dt = liked.getJSONObject(i)
            val tr = createOrFindTrack(
                dt.optString("title", "Трек"),
                dt.optString("artist", ""),
                dt.optLong("duration_ms", 0L),
                dt.optString("source_type", "youtube"),
                if (dt.isNull("source_url")) null else dt.optString("source_url"),
                if (dt.isNull("source_id")) null else dt.optString("source_id"),
                if (dt.isNull("source_title")) null else dt.optString("source_title"),
                null,
                if (dt.isNull("cover_remote_url")) null else dt.optString("cover_remote_url"),
                if (dt.isNull("spotify_id")) null else dt.optString("spotify_id"),
                if (dt.isNull("spotify_uri")) null else dt.optString("spotify_uri")
            )
            if (!tr.optBoolean("is_liked", false)) toggleLike(tr.getLong("id"), true)
        }
        return addedPlaylists to addedTracks
    }
}
