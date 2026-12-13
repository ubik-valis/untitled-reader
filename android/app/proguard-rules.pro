# The native core's entry points are found by name.
-keep class com.ubik.reader.core.Core { native <methods>; }
# Called from the page script through addJavascriptInterface.
-keepclassmembers class com.ubik.reader.app.ReaderActivity$Bridge {
    @android.webkit.JavascriptInterface <methods>;
}
# Sync over WebDAV: the core calls HttpBridge.send and reads HttpResult's fields by name and
# signature (core/src/jni.rs, JniHttp).
-keep class com.ubik.reader.core.HttpResult {
    int status;
    byte[] body;
}
-keep interface com.ubik.reader.core.HttpBridge {
    com.ubik.reader.core.HttpResult send(java.lang.String, java.lang.String, java.lang.String, byte[]);
}
-keepclassmembers class * implements com.ubik.reader.core.HttpBridge {
    com.ubik.reader.core.HttpResult send(java.lang.String, java.lang.String, java.lang.String, byte[]);
}
