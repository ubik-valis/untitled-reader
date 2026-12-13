# The native core calls nothing back, but its entry points are found by name.
-keep class com.ubik.reader.core.Core { native <methods>; }
# Called from the page script through addJavascriptInterface.
-keepclassmembers class com.ubik.reader.app.ReaderActivity$Bridge {
    @android.webkit.JavascriptInterface <methods>;
}
