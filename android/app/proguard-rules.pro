# Keep Kotlin/Java JNI bridge methods called from libzuno_vlc.so
-keep class com.koda.player.KodaBridge { *; }
-keep class com.koda.player.YouTubeExtractor { *; }
-keep class org.videolan.libvlc.** { *; }
