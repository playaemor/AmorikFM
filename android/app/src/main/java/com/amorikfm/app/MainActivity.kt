package com.amorikfm.app

import android.Manifest
import android.annotation.SuppressLint
import android.content.ContentValues
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.MediaStore
import android.provider.Settings
import android.webkit.JavascriptInterface
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Toast
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import okhttp3.Request
import org.json.JSONObject
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlin.concurrent.thread

class MainActivity : AppCompatActivity() {

    private lateinit var webView: WebView
    private var filePathCallback: ValueCallback<Array<Uri>>? = null
    private var lastRootBackMs: Long = 0L

    private val fileChooserLauncher = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { result ->
        val cb = filePathCallback ?: return@registerForActivityResult
        filePathCallback = null
        val uris = WebChromeClient.FileChooserParams.parseResult(result.resultCode, result.data)
        cb.onReceiveValue(uris)
    }

    private val notifPermLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { }

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            if (ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                notifPermLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
            }
        }

        val svcIntent = Intent(this, PlaybackService::class.java)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            startForegroundService(svcIntent)
        } else {
            startService(svcIntent)
        }

        val app = application as AmorikApplication
        val port = app.server.start()

        webView = WebView(this).apply {
            setBackgroundColor(Color.parseColor("#0e131b"))
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                setRendererPriorityPolicy(WebView.RENDERER_PRIORITY_IMPORTANT, false)
            }
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.databaseEnabled = true
            settings.mediaPlaybackRequiresUserGesture = false
            settings.allowFileAccess = true
            settings.mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
            addJavascriptInterface(AmorikJsBridge(), "AmorikNative")

            webViewClient = object : WebViewClient() {
                override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean {
                    val uri = request?.url ?: return false
                    if (uri.scheme == "http" && uri.host == "127.0.0.1") {
                        return false
                    }
                    if (uri.scheme.equals("amorikfm", ignoreCase = true)) {
                        dispatchDeepLinkIntent(Intent(Intent.ACTION_VIEW, uri))
                        return true
                    }
                    runCatching { startActivity(Intent(Intent.ACTION_VIEW, uri)) }
                    return true
                }
            }

            setDownloadListener { url, _, _, mimeType, _ ->
                saveProfileDownload(url, mimeType ?: "application/json")
            }

            webChromeClient = object : WebChromeClient() {
                override fun onShowFileChooser(
                    webView: WebView?,
                    filePathCallback: ValueCallback<Array<Uri>>?,
                    fileChooserParams: FileChooserParams?
                ): Boolean {
                    this@MainActivity.filePathCallback?.onReceiveValue(null)
                    this@MainActivity.filePathCallback = filePathCallback
                    val accepts = fileChooserParams?.acceptTypes?.joinToString(",") ?: ""
                    val baseIntent = fileChooserParams?.createIntent() ?: Intent(Intent.ACTION_GET_CONTENT)
                    if (accepts.contains("json", true) || accepts.isBlank()) {
                        baseIntent.type = "*/*"
                    }
                    baseIntent.addCategory(Intent.CATEGORY_OPENABLE)
                    return runCatching {
                        fileChooserLauncher.launch(Intent.createChooser(baseIntent, "Выберите файл"))
                        true
                    }.getOrElse {
                        this@MainActivity.filePathCallback = null
                        false
                    }
                }
            }
        }

        AmorikApplication.apkInstallHandler = { apkFile -> installApkFile(apkFile) }
        PlaybackService.commandHandler = { cmd, arg ->
            runOnUiThread {
                val safeCmd = cmd.replace("'", "")
                webView.evaluateJavascript("window.__amorikNativeCmd && window.__amorikNativeCmd('$safeCmd', $arg);", null)
            }
        }

        setContentView(webView)
        if (savedInstanceState != null) {
            webView.restoreState(savedInstanceState)
        } else {
            webView.loadUrl("http://127.0.0.1:$port/")
        }

        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                webView.evaluateJavascript("window.__amorikHandleBack ? window.__amorikHandleBack() : 'root'") { raw ->
                    val handled = raw != null && raw.contains("handled")
                    if (!handled) {
                        val now = System.currentTimeMillis()
                        if (now - lastRootBackMs < 2000L) {
                            moveTaskToBack(true)
                        } else {
                            lastRootBackMs = now
                            Toast.makeText(
                                this@MainActivity,
                                "Нажмите ещё раз, чтобы свернуть AmorikFM",
                                Toast.LENGTH_SHORT
                            ).show()
                        }
                    }
                }
            }
        })
    }

    private fun dispatchDeepLinkIntent(intent: Intent?) {
        val data = intent?.dataString?.trim() ?: return
        if (!data.startsWith("amorikfm://", ignoreCase = true)) return
        intent.data = null
        LocalHttpServer.pendingDeepLink = data
        if (::webView.isInitialized) {
            val quoted = JSONObject.quote(data)
            runOnUiThread {
                webView.evaluateJavascript("window.__amorikOnDeepLink && window.__amorikOnDeepLink($quoted);", null)
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        dispatchDeepLinkIntent(intent)
    }

    override fun onResume() {
        super.onResume()
        AmorikApplication.apkInstallHandler = { apkFile -> installApkFile(apkFile) }
        PlaybackService.commandHandler = { cmd, arg ->
            runOnUiThread {
                val safeCmd = cmd.replace("'", "")
                webView.evaluateJavascript("window.__amorikNativeCmd && window.__amorikNativeCmd('$safeCmd', $arg);", null)
            }
        }
        dispatchDeepLinkIntent(intent)
        webView.evaluateJavascript("window.__amorikOnResume && window.__amorikOnResume();", null)
    }

    override fun onDestroy() {
        if (isFinishing) {
            if (::webView.isInitialized) {
                runCatching {
                    webView.evaluateJavascript("window.__amorikNativeCmd&&window.__amorikNativeCmd('stop',0);", null)
                    webView.onPause()
                    webView.pauseTimers()
                }
            }
            runCatching { stopService(Intent(this, PlaybackService::class.java)) }
            PlaybackService.commandHandler = null
            AmorikApplication.apkInstallHandler = null
        }
        super.onDestroy()
    }

    private fun installApkFile(apkFile: File) {
        runOnUiThread {
            runCatching {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && !packageManager.canRequestPackageInstalls()) {
                    Toast.makeText(this, "Разрешите установку обновлений для AmorikFM и нажмите Обновить ещё раз", Toast.LENGTH_LONG).show()
                    val permIntent = Intent(
                        Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                        Uri.parse("package:$packageName")
                    )
                    startActivity(permIntent)
                    return@runCatching
                }
                val uri = FileProvider.getUriForFile(this, "$packageName.fileprovider", apkFile)
                val installIntent = Intent(Intent.ACTION_VIEW).apply {
                    setDataAndType(uri, "application/vnd.android.package-archive")
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION)
                }
                startActivity(installIntent)
            }.onFailure { err ->
                Toast.makeText(this, "Ошибка запуска установщика: ${err.message}", Toast.LENGTH_LONG).show()
            }
        }
    }

    inner class AmorikJsBridge {
        @JavascriptInterface
        fun updatePlaybackState(json: String) {
            PlaybackService.updateFromBridge(applicationContext, json)
        }

        @JavascriptInterface
        fun getPlaybackState(): String = PlaybackService.latestStateJson ?: ""
    }

    private fun saveProfileDownload(url: String, mime: String) {
        thread(isDaemon = true) {
            runCatching {
                val req = Request.Builder().url(url).build()
                val bytes = OkHttpDownloader.getInstance().client.newCall(req).execute().use { resp ->
                    if (!resp.isSuccessful) throw IllegalStateException("HTTP ${resp.code}")
                    resp.body?.bytes() ?: throw IllegalStateException("Пустой ответ")
                }
                val date = SimpleDateFormat("yyyy-MM-dd", Locale.US).format(Date())
                val fileName = "amorikfm-profile-$date.json"

                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    val cv = ContentValues().apply {
                        put(MediaStore.Downloads.DISPLAY_NAME, fileName)
                        put(MediaStore.Downloads.MIME_TYPE, "application/json")
                        put(MediaStore.Downloads.IS_PENDING, 1)
                    }
                    val uri = contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, cv)
                        ?: throw IllegalStateException("Не удалось создать файл")
                    contentResolver.openOutputStream(uri)?.use { it.write(bytes) }
                    cv.clear()
                    cv.put(MediaStore.Downloads.IS_PENDING, 0)
                    contentResolver.update(uri, cv, null, null)
                } else {
                    @Suppress("DEPRECATION")
                    val dir = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
                    dir.mkdirs()
                    File(dir, fileName).writeBytes(bytes)
                }

                runOnUiThread {
                    Toast.makeText(this, "Сохранено в Загрузки: $fileName", Toast.LENGTH_LONG).show()
                }
            }.onFailure { err ->
                runOnUiThread {
                    Toast.makeText(this, "Ошибка сохранения: ${err.message}", Toast.LENGTH_LONG).show()
                }
            }
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        webView.saveState(outState)
    }
}
