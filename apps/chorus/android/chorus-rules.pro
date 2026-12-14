# R8 rules for the release build (copied into gen/android/app by build.sh; every *.pro there is read).
# Rust calls these by name over JNI (src/android.rs), which R8 can't see: without the rules it
# deleted Native.nowPlaying, so the playback service never started on the phone (owner, 2026-12-14:
# no player in the notifications, Bluetooth buttons dead, the music stopped in the background).
-keep class org.chorus.app.Native { *; }
-keep class org.chorus.app.PlaybackService { *; }
-keep class org.chorus.app.PlaybackService$Showing { *; }
