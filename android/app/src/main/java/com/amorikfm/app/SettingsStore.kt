package com.amorikfm.app

import android.content.Context
import org.json.JSONObject
import java.io.File

class SettingsStore(context: Context) {
    val dataDir = File(context.filesDir, "data").apply { mkdirs() }
    val coversDir = File(dataDir, "covers").apply { mkdirs() }
    val audioDir = File(dataDir, "audio").apply { mkdirs() }
    val videoDir = File(dataDir, "video").apply { mkdirs() }
    val previewDir = File(dataDir, "preview").apply { mkdirs() }
    val settingsFile = File(dataDir, "settings.json")

    @Synchronized
    fun load(): JSONObject {
        val base = JSONObject()
            .put("auto_download", false)
            .put("data_saver", false)
            .put("video_bg_mode", "auto")
            .put("glass_blur", true)
            .put("perf_mode", false)
            .put("theme", "amorik")
            .put("surface_style", "glass")
            .put(
                "custom_colors",
                JSONObject()
                    .put("accent", "#00e5a3")
                    .put("bg_base", "#0e1218")
                    .put("bg_elevated", "#161c26")
                    .put("text_primary", "#f3f6fb")
            )
            .put("custom_bg_file", JSONObject.NULL)
            .put("cover_repair_v21", false)
            .put("download_format", "mp3")
            .put("export_to_music", true)
            .put("auto_cache_frequent", true)
            .put("loudness_normalization", true)
            .put("auto_download_video", false)

        if (settingsFile.isFile) {
            runCatching {
                val saved = JSONObject(settingsFile.readText(Charsets.UTF_8))
                val keys = saved.keys()
                while (keys.hasNext()) {
                    val k = keys.next()
                    base.put(k, saved.get(k))
                }
            }
        } else {
            save(base)
        }
        return base
    }

    @Synchronized
    fun save(obj: JSONObject) {
        settingsFile.writeText(obj.toString(2), Charsets.UTF_8)
    }

    @Synchronized
    fun update(patch: JSONObject): JSONObject {
        val cur = load()
        val keys = listOf(
            "auto_download", "data_saver", "video_bg_mode",
            "glass_blur", "perf_mode", "theme", "surface_style", "custom_colors", "cover_repair_v21",
            "download_format", "export_to_music", "auto_cache_frequent",
            "loudness_normalization", "auto_download_video"
        )
        for (k in keys) {
            if (patch.has(k) && !patch.isNull(k)) {
                if (k == "download_format") {
                    val fmt = patch.optString(k, "mp3").lowercase()
                    if (fmt in setOf("mp3", "flac", "original")) cur.put(k, fmt)
                } else {
                    cur.put(k, patch.get(k))
                }
            }
        }
        save(cur)
        return cur
    }

    fun toPublicJson(): JSONObject {
        val s = load()
        val bgFile = s.optString("custom_bg_file", "")
        val bgValid = bgFile.isNotEmpty() && File(coversDir, bgFile).isFile
        val audioMb = ((dirBytes(audioDir) / (1024.0 * 1024.0)) * 10.0).toLong() / 10.0
        val videoMb = ((dirBytes(videoDir) / (1024.0 * 1024.0)) * 10.0).toLong() / 10.0
        return JSONObject()
            .put("version", "2.2.0")
            .put("platform", "android")
            .put("auto_download", s.optBoolean("auto_download", false))
            .put("data_saver", s.optBoolean("data_saver", false))
            .put("video_bg_mode", s.optString("video_bg_mode", "auto"))
            .put("glass_blur", s.optBoolean("glass_blur", true))
            .put("perf_mode", s.optBoolean("perf_mode", false))
            .put("theme", s.optString("theme", "amorik"))
            .put("surface_style", s.optString("surface_style", "glass"))
            .put("custom_colors", s.optJSONObject("custom_colors") ?: JSONObject())
            .put("custom_bg_url", if (bgValid) "/api/covers/$bgFile" else JSONObject.NULL)
            .put("download_format", s.optString("download_format", "mp3"))
            .put("export_to_music", s.optBoolean("export_to_music", true))
            .put("auto_cache_frequent", s.optBoolean("auto_cache_frequent", true))
            .put("loudness_normalization", s.optBoolean("loudness_normalization", true))
            .put("auto_download_video", s.optBoolean("auto_download_video", false))
            .put("music_dir", "Music/AmorikFM")
            .put("video_cache_mb", videoMb)
            .put("audio_cache_mb", audioMb)
    }

    private fun dirBytes(dir: File): Long =
        dir.listFiles()?.filter { it.isFile }?.sumOf { it.length() } ?: 0L
}
