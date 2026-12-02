package dev.yunexal.mobile

import android.annotation.SuppressLint
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.net.http.SslError
import android.os.Bundle
import android.text.InputType
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.SslErrorHandler
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.CheckBox
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AlertDialog
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import java.util.UUID

class MainActivity : AppCompatActivity() {

    private lateinit var store: HostStore
    private lateinit var webView: WebView
    private lateinit var progressBar: ProgressBar
    private lateinit var hostTitleView: TextView
    private lateinit var statusDotView: View
    private lateinit var errorOverlay: LinearLayout
    private lateinit var errorDetailView: TextView

    private var activeHost: PanelHost? = null
    private var fileChooserCallback: ValueCallback<Array<Uri>>? = null

    private val fileChooserLauncher = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult(),
    ) { result ->
        val uris = WebChromeClient.FileChooserParams.parseResult(result.resultCode, result.data)
        fileChooserCallback?.onReceiveValue(uris)
        fileChooserCallback = null
    }

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        window.statusBarColor = COLOR_SURFACE
        window.navigationBarColor = COLOR_BG
        WindowCompat.setDecorFitsSystemWindows(window, false)
        WindowInsetsControllerCompat(window, window.decorView).apply {
            isAppearanceLightStatusBars = false
            isAppearanceLightNavigationBars = false
        }

        store = HostStore(this)
        setContentView(buildRootLayout())
        configureWebView()

        onBackPressedDispatcher.addCallback(
            this,
            object : OnBackPressedCallback(true) {
                override fun handleOnBackPressed() {
                    if (webView.canGoBack()) {
                        webView.goBack()
                    } else {
                        isEnabled = false
                        onBackPressedDispatcher.onBackPressed()
                    }
                }
            },
        )

        val current = store.activeHost()
        if (current != null) {
            connectHost(current)
        } else {
            updateHeader(null, StatusState.IDLE)
            showEmptyError("No Yunexal Panel host configured yet.")
            showEditHostDialog(existing = null, mandatoryFirstSetup = true)
        }
    }

    private fun buildRootLayout(): View {
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(COLOR_BG)
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }

        // Top control bar wrapped in a status-bar-inset container
        val topBarContainer = FrameLayout(this).apply {
            setBackgroundColor(COLOR_SURFACE)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
        }

        val topBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(COLOR_SURFACE)
            setPadding(dp(12), dp(6), dp(10), dp(6))
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                dp(44),
            )
        }

        statusDotView = View(this).apply {
            layoutParams = LinearLayout.LayoutParams(dp(8), dp(8)).apply {
                marginEnd = dp(8)
            }
            background = circleDrawable(COLOR_MUTED)
        }
        topBar.addView(statusDotView)

        hostTitleView = TextView(this).apply {
            text = "Yunexal"
            setTextColor(COLOR_TEXT)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
            setOnClickListener { showHostsDialog() }
        }
        topBar.addView(hostTitleView)

        topBar.addView(
            makeTopButton("Reload") {
                val host = activeHost
                if (host != null) {
                    hideError()
                    if (webView.url.isNullOrBlank() || webView.url == "about:blank") {
                        webView.loadUrl(host.url)
                    } else {
                        webView.reload()
                    }
                } else {
                    showEditHostDialog(null, mandatoryFirstSetup = false)
                }
            }.apply {
                (layoutParams as LinearLayout.LayoutParams).marginEnd = dp(6)
            },
        )

        topBar.addView(makeTopButton("Hosts") { showHostsDialog() })
        topBarContainer.addView(topBar)
        root.addView(topBarContainer)

        // 1px hairline border
        root.addView(
            View(this).apply {
                setBackgroundColor(COLOR_BORDER)
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    dp(1),
                )
            },
        )

        // Slim indeterminate/determinate loading bar
        progressBar = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            max = 100
            progress = 0
            visibility = View.GONE
            progressDrawable.setTint(COLOR_ACCENT)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                dp(2),
            )
        }
        root.addView(progressBar)

        // Content stack (WebView + dark error overlay)
        val contentFrame = FrameLayout(this).apply {
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                0,
                1f,
            )
        }

        webView = WebView(this).apply {
            setBackgroundColor(COLOR_BG)
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }
        contentFrame.addView(webView)

        errorOverlay = buildErrorOverlay()
        contentFrame.addView(errorOverlay)

        root.addView(contentFrame)

        ViewCompat.setOnApplyWindowInsetsListener(root) { _, windowInsets ->
            val insets = windowInsets.getInsets(
                WindowInsetsCompat.Type.systemBars() or
                    WindowInsetsCompat.Type.displayCutout() or
                    WindowInsetsCompat.Type.ime(),
            )
            topBarContainer.setPadding(insets.left, insets.top, insets.right, 0)
            contentFrame.setPadding(insets.left, 0, insets.right, insets.bottom)
            WindowInsetsCompat.CONSUMED
        }
        ViewCompat.requestApplyInsets(root)

        return root
    }

    private fun buildErrorOverlay(): LinearLayout {
        val overlay = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setBackgroundColor(COLOR_BG)
            setPadding(dp(24), dp(24), dp(24), dp(24))
            visibility = View.GONE
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }

        val title = TextView(this).apply {
            text = "Connection unavailable"
            setTextColor(COLOR_TEXT)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 17f)
            typeface = Typeface.create("sans-serif-medium", Typeface.BOLD)
            gravity = Gravity.CENTER
        }
        overlay.addView(title)

        errorDetailView = TextView(this).apply {
            setTextColor(COLOR_MUTED)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            gravity = Gravity.CENTER
            setPadding(0, dp(8), 0, dp(20))
        }
        overlay.addView(errorDetailView)

        val btnRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
        }

        btnRow.addView(
            makeAccentButton("Retry") {
                val host = activeHost
                if (host != null) {
                    connectHost(host)
                } else {
                    showHostsDialog()
                }
            }.apply {
                (layoutParams as LinearLayout.LayoutParams).marginEnd = dp(10)
            },
        )

        btnRow.addView(makeTopButton("Switch Host") { showHostsDialog() })
        overlay.addView(btnRow)
        return overlay
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun configureWebView() {
        CookieManager.getInstance().apply {
            setAcceptCookie(true)
            setAcceptThirdPartyCookies(webView, true)
        }

        webView.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            databaseEnabled = true
            useWideViewPort = true
            loadWithOverviewMode = true
            mixedContentMode = WebSettings.MIXED_CONTENT_COMPATIBILITY_MODE
            cacheMode = WebSettings.LOAD_DEFAULT
            setSupportZoom(false)
            builtInZoomControls = false
            displayZoomControls = false
            userAgentString = "$userAgentString YunexalMobile/${BuildConfig.VERSION_NAME}"
        }

        webView.webChromeClient = object : WebChromeClient() {
            override fun onProgressChanged(view: WebView?, newProgress: Int) {
                if (newProgress in 1..99) {
                    progressBar.visibility = View.VISIBLE
                    progressBar.progress = newProgress
                } else {
                    progressBar.visibility = View.GONE
                }
            }

            override fun onShowFileChooser(
                webView: WebView?,
                filePathCallback: ValueCallback<Array<Uri>>?,
                fileChooserParams: FileChooserParams?,
            ): Boolean {
                fileChooserCallback?.onReceiveValue(null)
                fileChooserCallback = filePathCallback
                return try {
                    val intent = fileChooserParams?.createIntent()
                        ?: Intent(Intent.ACTION_GET_CONTENT).apply {
                            addCategory(Intent.CATEGORY_OPENABLE)
                            type = "*/*"
                        }
                    fileChooserLauncher.launch(intent)
                    true
                } catch (_: Exception) {
                    fileChooserCallback = null
                    false
                }
            }
        }

        webView.webViewClient = object : WebViewClient() {
            override fun onPageStarted(view: WebView?, url: String?, favicon: Bitmap?) {
                hideError()
                updateHeader(activeHost, StatusState.LOADING)
            }

            override fun onPageFinished(view: WebView?, url: String?) {
                CookieManager.getInstance().flush()
                if (errorOverlay.visibility != View.VISIBLE) {
                    updateHeader(activeHost, StatusState.ONLINE)
                }
            }

            override fun onReceivedError(
                view: WebView?,
                request: WebResourceRequest?,
                error: WebResourceError?,
            ) {
                if (request?.isForMainFrame == true) {
                    val desc = error?.description?.toString().orEmpty().ifBlank { "Network error" }
                    val url = activeHost?.url ?: request.url?.toString().orEmpty()
                    updateHeader(activeHost, StatusState.OFFLINE)
                    showEmptyError("$url\n$desc")
                }
            }

            @SuppressLint("WebViewClientOnReceivedSslError")
            override fun onReceivedSslError(
                view: WebView?,
                handler: SslErrorHandler?,
                error: SslError?,
            ) {
                if (activeHost?.allowSelfSignedTls == true) {
                    handler?.proceed()
                } else {
                    handler?.cancel()
                    updateHeader(activeHost, StatusState.OFFLINE)
                    showEmptyError(
                        "TLS certificate was rejected for ${activeHost?.url}.\n" +
                            "Enable 'Allow self-signed TLS (LAN)' for this host if it uses a local certificate.",
                    )
                }
            }
        }
    }

    private fun connectHost(host: PanelHost) {
        activeHost = host
        store.setActiveHost(host.id)
        hideError()
        updateHeader(host, StatusState.LOADING)
        webView.loadUrl(host.url)
    }

    private fun updateHeader(host: PanelHost?, state: StatusState) {
        hostTitleView.text = host?.name ?: "Yunexal"
        val color = when (state) {
            StatusState.ONLINE -> COLOR_OK
            StatusState.LOADING -> COLOR_ACCENT
            StatusState.OFFLINE -> COLOR_DANGER
            StatusState.IDLE -> COLOR_MUTED
        }
        statusDotView.background = circleDrawable(color)
    }

    private fun showEmptyError(detail: String) {
        errorDetailView.text = detail
        errorOverlay.visibility = View.VISIBLE
    }

    private fun hideError() {
        errorOverlay.visibility = View.GONE
    }

    private fun showHostsDialog() {
        val hosts = store.listHosts()
        val container = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(12), dp(16), dp(8))
        }

        var dialog: AlertDialog? = null

        if (hosts.isEmpty()) {
            container.addView(
                TextView(this).apply {
                    text = "No panels added yet."
                    setTextColor(COLOR_MUTED)
                    setPadding(dp(4), dp(8), dp(4), dp(12))
                },
            )
        } else {
            val scroll = ScrollView(this)
            val listLayout = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
            }
            for (h in hosts) {
                val isCurrent = h.id == activeHost?.id
                val row = LinearLayout(this).apply {
                    orientation = LinearLayout.HORIZONTAL
                    gravity = Gravity.CENTER_VERTICAL
                    setPadding(dp(10), dp(10), dp(8), dp(10))
                    background = roundedDrawable(
                        fill = if (isCurrent) COLOR_ELEVATED else COLOR_SURFACE,
                        stroke = if (isCurrent) COLOR_ACCENT else COLOR_BORDER,
                    )
                    layoutParams = LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                    ).apply {
                        bottomMargin = dp(8)
                    }
                    setOnClickListener {
                        dialog?.dismiss()
                        connectHost(h)
                    }
                }

                val textCol = LinearLayout(this).apply {
                    orientation = LinearLayout.VERTICAL
                    layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
                }
                textCol.addView(
                    TextView(this).apply {
                        text = h.name + if (h.allowSelfSignedTls) "  [TLS-LAN]" else ""
                        setTextColor(COLOR_TEXT)
                        setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
                        typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
                    },
                )
                textCol.addView(
                    TextView(this).apply {
                        text = h.url
                        setTextColor(COLOR_MUTED)
                        setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
                        maxLines = 1
                        ellipsize = TextUtils.TruncateAt.END
                    },
                )
                row.addView(textCol)

                row.addView(
                    makeTopButton("Edit") {
                        dialog?.dismiss()
                        showEditHostDialog(existing = h, mandatoryFirstSetup = false)
                    },
                )
                listLayout.addView(row)
            }
            scroll.addView(listLayout)
            container.addView(scroll)
        }

        dialog = AlertDialog.Builder(this, androidx.appcompat.R.style.Theme_AppCompat_Dialog_Alert)
            .setTitle("Yunexal Panels")
            .setView(container)
            .setPositiveButton("+ Add Host") { _, _ ->
                showEditHostDialog(existing = null, mandatoryFirstSetup = false)
            }
            .setNegativeButton("Close", null)
            .create()
        dialog.show()
    }

    private fun showEditHostDialog(existing: PanelHost?, mandatoryFirstSetup: Boolean) {
        val form = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20), dp(12), dp(20), dp(4))
        }

        val nameInput = EditText(this).apply {
            hint = "Name (e.g. Homelab)"
            setText(existing?.name.orEmpty())
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_WORDS
        }
        val urlInput = EditText(this).apply {
            hint = "Panel URL (e.g. http://10.20.0.130 or https://panel.example.com)"
            setText(existing?.url.orEmpty())
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
        }
        val tlsCheckbox = CheckBox(this).apply {
            text = "Allow self-signed TLS (LAN)"
            isChecked = existing?.allowSelfSignedTls ?: false
            setPadding(0, dp(8), 0, 0)
        }

        form.addView(nameInput)
        form.addView(urlInput)
        form.addView(tlsCheckbox)

        val builder = AlertDialog.Builder(this, androidx.appcompat.R.style.Theme_AppCompat_Dialog_Alert)
            .setTitle(if (existing == null) "Add Yunexal Panel" else "Edit Panel")
            .setView(form)
            .setCancelable(!mandatoryFirstSetup)
            .setPositiveButton("Connect") { _, _ ->
                val rawUrl = urlInput.text?.toString().orEmpty().trim()
                val normalized = HostStore.normalizeUrl(rawUrl)
                if (normalized.isEmpty()) {
                    Toast.makeText(this, "Enter a valid panel URL", Toast.LENGTH_SHORT).show()
                    if (mandatoryFirstSetup) {
                        showEditHostDialog(existing, mandatoryFirstSetup = true)
                    }
                    return@setPositiveButton
                }
                val saved = store.upsertHost(
                    PanelHost(
                        id = existing?.id ?: UUID.randomUUID().toString(),
                        name = nameInput.text?.toString().orEmpty(),
                        url = normalized,
                        allowSelfSignedTls = tlsCheckbox.isChecked,
                    ),
                )
                connectHost(saved)
            }

        if (existing != null) {
            builder.setNeutralButton("Delete") { _, _ ->
                store.deleteHost(existing.id)
                val next = store.activeHost()
                if (next != null) {
                    connectHost(next)
                } else {
                    activeHost = null
                    updateHeader(null, StatusState.IDLE)
                    showEmptyError("No Yunexal Panel host configured.")
                }
            }
        }
        if (!mandatoryFirstSetup) {
            builder.setNegativeButton("Cancel", null)
        }

        builder.show()
    }

    private fun makeTopButton(label: String, onClick: () -> Unit): TextView {
        return TextView(this).apply {
            text = label
            setTextColor(COLOR_TEXT)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            setPadding(dp(10), dp(6), dp(10), dp(6))
            background = roundedDrawable(COLOR_ELEVATED, COLOR_BORDER)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
            setOnClickListener { onClick() }
        }
    }

    private fun makeAccentButton(label: String, onClick: () -> Unit): TextView {
        return TextView(this).apply {
            text = label
            setTextColor(Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            typeface = Typeface.create("sans-serif-medium", Typeface.BOLD)
            setPadding(dp(16), dp(8), dp(16), dp(8))
            background = roundedDrawable(COLOR_ACCENT, COLOR_ACCENT)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
            setOnClickListener { onClick() }
        }
    }

    private fun roundedDrawable(fill: Int, stroke: Int): GradientDrawable {
        return GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadius = dp(6).toFloat()
            setColor(fill)
            setStroke(dp(1), stroke)
        }
    }

    private fun circleDrawable(color: Int): GradientDrawable {
        return GradientDrawable().apply {
            shape = GradientDrawable.OVAL
            setColor(color)
        }
    }

    private fun dp(value: Int): Int {
        return TypedValue.applyDimension(
            TypedValue.COMPLEX_UNIT_DIP,
            value.toFloat(),
            resources.displayMetrics,
        ).toInt()
    }

    private enum class StatusState {
        IDLE,
        LOADING,
        ONLINE,
        OFFLINE,
    }

    companion object {
        private val COLOR_BG = Color.parseColor("#090A0C")
        private val COLOR_SURFACE = Color.parseColor("#0D0F12")
        private val COLOR_ELEVATED = Color.parseColor("#161A21")
        private val COLOR_BORDER = Color.parseColor("#20242D")
        private val COLOR_TEXT = Color.parseColor("#E6E8EC")
        private val COLOR_MUTED = Color.parseColor("#9CA3AF")
        private val COLOR_ACCENT = Color.parseColor("#3B82F6")
        private val COLOR_OK = Color.parseColor("#22C55E")
        private val COLOR_DANGER = Color.parseColor("#EF4444")
    }
}
