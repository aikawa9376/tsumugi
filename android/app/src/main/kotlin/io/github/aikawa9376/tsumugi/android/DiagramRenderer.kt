package io.github.aikawa9376.tsumugi.android

import android.annotation.SuppressLint
import android.content.ComponentCallbacks2
import android.content.Context
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Handler
import android.os.Looper
import android.util.Base64
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import java.util.zip.GZIPInputStream
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONObject

internal data class DiagramKey(
    val kind: String,
    val source: String,
    val scheme: String,
    val tokens: String,
    val fontSize: Float,
    val density: Float,
)

internal data class DiagramResult(val bitmap: Bitmap? = null, val error: String? = null)

internal object DiagramRenderer : ComponentCallbacks2 {
    private val cache = BytesCache<DiagramKey, DiagramResult>(32 * 1024 * 1024, 64) {
        it.bitmap?.allocationByteCount ?: 0
    }
    private val lock = Mutex()
    private val handler = Handler(Looper.getMainLooper())
    private val idle = Runnable { release() }
    private var page: Page? = null
    private var registered = false

    fun cached(key: DiagramKey) = cache[key]

    // Only a visible row that missed the cache reaches the WebView.
    suspend fun render(context: Context, key: DiagramKey): DiagramResult = withContext(Dispatchers.Main.immediate) {
        lock.withLock {
            cached(key)?.let { return@withLock it }
            val app = context.applicationContext
            if (!registered) {
                app.registerComponentCallbacks(this@DiagramRenderer)
                registered = true
            }
            handler.removeCallbacks(idle)
            // Let the one active request finish for the cache when its row
            // scrolls away. The rows waiting on the mutex remain cancellable.
            withContext(NonCancellable) {
                try {
                    val result = withTimeoutOrNull(20_000) {
                        val worker = page ?: Page(app).also { page = it }
                        worker.draw(key)
                    } ?: error("Drawing timed out")
                    cache.put(key, result)
                    result
                } catch (e: Exception) {
                    release()
                    DiagramResult(error = e.message ?: "Drawing failed")
                } finally {
                    if (page != null) handler.postDelayed(idle, 60_000)
                }
            }
        }
    }

    private fun release() {
        handler.removeCallbacks(idle)
        val old = page
        page = null
        old?.destroy()
    }

    override fun onConfigurationChanged(newConfig: Configuration) = Unit
    override fun onTrimMemory(level: Int) = onLowMemory()
    override fun onLowMemory() {
        cache.clear()
        release()
    }

    @SuppressLint("SetJavaScriptEnabled")
    private class Page(private val app: Context) {
        private val ready = CompletableDeferred<Unit>()
        @Volatile private var reply = CompletableDeferred<String>()
        private var installed = false
        private val view = WebView(app).apply {
            settings.apply {
                blockNetworkLoads = true
                allowFileAccess = false
                allowContentAccess = false
                javaScriptEnabled = true
            }
            webViewClient = object : WebViewClient() {
                override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = true
                override fun onPageFinished(view: WebView, url: String) {
                    ready.complete(Unit)
                }
                override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                    if (page === this@Page) release()
                    return true
                }
            }
            addJavascriptInterface(object {
                @JavascriptInterface
                fun postMessage(json: String) {
                    reply.complete(json)
                }
            }, "ipc")
            // html2canvas sizes its temporary frame from the viewport. No
            // parent will measure this detached view.
            val screen = app.resources.displayMetrics
            layout(0, 0, screen.widthPixels, screen.heightPixels)
            loadDataWithBaseURL(null, HTML, "text/html", "utf-8", null)
        }

        fun destroy() {
            val failure = IllegalStateException("Drawing stopped")
            ready.completeExceptionally(failure)
            reply.completeExceptionally(failure)
            view.destroy()
        }

        private suspend fun install() {
            val scripts = withContext(Dispatchers.IO) {
                fun bundle(name: String) =
                    GZIPInputStream(app.assets.open("diagrams/$name.gz")).use { it.readBytes() }
                val css = Base64.encodeToString(bundle("embed.css"), Base64.NO_WRAP)
                listOf(
                    app.assets.open("diagrams/page.js").bufferedReader().use { it.readText() },
                    "window.__tsumugiSetCss('$css')",
                    bundle("page-math.iife.js").decodeToString(),
                    bundle("page-mermaid.iife.js").decodeToString(),
                )
            }
            ready.await()
            check(page === this)
            for (script in scripts) view.evaluateJavascript(script, null)
            installed = true
        }

        suspend fun draw(key: DiagramKey): DiagramResult {
            if (!installed) install()
            val request = JSONObject()
                .put("kind", key.kind).put("source", key.source)
                .put("scheme", key.scheme).put("tokens", key.tokens)
                .put("font_size", key.fontSize).put("scale", key.density)
            val encoded = Base64.encodeToString(request.toString().toByteArray(), Base64.NO_WRAP)
            reply = CompletableDeferred()
            view.evaluateJavascript("window.__tsumugiRender('$encoded')", null)
            val json = reply.await()
            return withContext(Dispatchers.Default) {
                val result = JSONObject(json)
                if (result.getBoolean("ok")) {
                    val bytes = Base64.decode(result.getString("png"), Base64.DEFAULT)
                    val image = BitmapFactory.decodeByteArray(bytes, 0, bytes.size) ?: error("Invalid drawing")
                    DiagramResult(bitmap = image)
                } else {
                    DiagramResult(error = result.getString("error").take(180))
                }
            }
        }
    }

    private const val HTML = """<!doctype html><html><head>
        <meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline';
            img-src data:; font-src data:; frame-src about:; base-uri 'none'; form-action 'none'">
        <style id="arto-css"></style><style id="tsumugi-theme"></style>
        <style>html,body,.markdown-viewer{margin:0;padding:0;background:transparent!important}
        #stage{display:inline-block;width:max-content;color:var(--fgColor-default)}</style>
        </head><body><div class="markdown-viewer"><div id="stage"></div></div></body></html>"""
}
