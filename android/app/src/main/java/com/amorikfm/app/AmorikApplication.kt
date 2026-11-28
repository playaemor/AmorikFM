package com.amorikfm.app

import android.app.Application
import org.schabi.newpipe.extractor.NewPipe
import org.schabi.newpipe.extractor.localization.Localization
import java.io.File
import kotlin.concurrent.thread

class AmorikApplication : Application() {
    companion object {
        @Volatile
        var apkInstallHandler: ((File) -> Unit)? = null
    }

    lateinit var settings: SettingsStore
        private set
    lateinit var db: AmorikDb
        private set
    lateinit var media: AmorikMedia
        private set
    lateinit var server: LocalHttpServer
        private set

    override fun onCreate() {
        super.onCreate()
        NewPipe.init(OkHttpDownloader.getInstance(), Localization("ru", "RU"))
        settings = SettingsStore(this)
        db = AmorikDb(this, settings)
        db.ensureSeeded()
        media = AmorikMedia(this, settings, db)
        server = LocalHttpServer(this, settings, db, media)
        server.start()
        thread(isDaemon = true, name = "amorik-cover-repair") {
            runCatching { media.repairLegacyCoversIfNeeded() }
        }
    }
}
