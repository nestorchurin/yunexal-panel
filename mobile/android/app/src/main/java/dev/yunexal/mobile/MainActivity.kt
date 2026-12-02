package dev.yunexal.mobile

import android.annotation.SuppressLint
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import android.view.Gravity
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity

/**
 * Experimental Android WebView shell for Yunexal Panel.
 * Best-effort build: no stability guarantees; wraps the embedded React+TS Control Plane UI.
 */
class MainActivity : AppCompatActivity() {

    private lateinit var webView: WebView
    private var fileCallback: ValueCallback<Array<Uri>>? = null

    private val filePicker = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { result ->
        val uris = WebChromeClient.FileChooserParams.parseResult(result.resultCode, result.data)
        fileCallback?.onReceiveValue(uris)
        fileCallback = null
    }

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        window.statusBarColor = Color.parseColor("#090a0c")
        window.navigationBarColor = Color.parseColor("#090a0c")

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.parseColor("#090a0c"))
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
        }

        // Compact top bar for switching panel endpoints
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(Color.parseColor("#0d0f12"))
            setPadding(24, 14, 24, 14)
        }
        val title = TextView(this).apply {
            text = "YUNEXAL MOBILE · EXPERIMENTAL"
            setTextColor(Color.parseColor("#a0a7b5"))
            textSize = 11f
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        val switchBtn = Button(this).apply {
            text = "Host"
            textSize = 11f
            setTextColor(Color.parseColor("#e6e8ec"))
            setBackgroundColor(Color.parseColor("#161920"))
            setOnClickListener { promptServerUrl() }
        }
        bar.addView(title)
        bar.addView(switchBtn)

        webView = WebView(this).apply {
            setBackgroundColor(Color.parseColor("#090a0c"))
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                0,
                1f
            )
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.databaseEnabled = true
            settings.cacheMode = WebSettings.LOAD_DEFAULT
            settings.mixedContentMode = WebSettings.MIXED_CONTENT_COMPATIBILITY_MODE

            CookieManager.getInstance().setAcceptCookie(true)
            CookieManager.getInstance().setAcceptThirdPartyCookies(this, true)

            webViewClient = object : WebViewClient() {
                override fun shouldOverrideUrlLoading(
                    view: WebView?,
                    request: WebResourceRequest?
                ): Boolean {
                    val uri = request?.url ?: return false
                    val savedHost = Uri.parse(savedUrl()).host
                    return if (uri.host == savedHost) {
                        false
                    } else {
                        startActivity(Intent(Intent.ACTION_VIEW, uri))
                        true
                    }
                }
            }

            webChromeClient = object : WebChromeClient() {
                override fun onShowFileChooser(
                    view: WebView?,
                    filePathCallback: ValueCallback<Array<Uri>>?,
                    fileChooserParams: FileChooserParams?
                ): Boolean {
                    fileCallback?.onReceiveValue(null)
                    fileCallback = filePathCallback
                    val intent = fileChooserParams?.createIntent() ?: return false
                    filePicker.launch(intent)
                    return true
                }
            }
        }

        root.addView(bar)
        root.addView(webView)
        setContentView(root)

        val url = savedUrl()
        if (url.isBlank()) {
            promptServerUrl()
        } else {
            webView.loadUrl(url)
        }
    }

    private fun prefs() = getSharedPreferences("yunexal_mobile", Context.MODE_PRIVATE)
    private fun savedUrl(): String = prefs().getString("panel_url", "") ?: ""

    private fun promptServerUrl() {
        val input = EditText(this).apply {
            hint = "https://panel.example.com or http://10.20.0.130"
            setText(savedUrl())
            setSingleLine(true)
        }
        AlertDialog.Builder(this)
            .setTitle("Yunexal Panel URL (Experimental)")
            .setMessage("Enter the base URL of your Yunexal Panel instance. Best-effort mobile client; no reliability guarantees.")
            .setView(input)
            .setCancelable(savedUrl().isNotBlank())
            .setPositiveButton("Connect") { _, _ ->
                var raw = input.text.toString().trim().trimEnd('/')
                if (raw.isNotEmpty() && !raw.startsWith("http://") && !raw.startsWith("https://")) {
                    raw = "https://$raw"
                }
                if (raw.isNotEmpty()) {
                    prefs().edit().putString("panel_url", raw).apply()
                    webView.loadUrl(raw)
                }
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        if (::webView.isInitialized && webView.canGoBack()) {
            webView.goBack()
        } else {
            super.onBackPressed()
        }
    }
}
