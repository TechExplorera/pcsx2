# El código nativo de RetroArch (libretroarch-activity.so) busca por nombre, con JNI, métodos y
# campos de estas clases Java. Si R8 los quita o los renombra en la variante Release,
# GetMethodID devuelve null y el proceso :retroarch aborta ("JNI DETECTED ERROR: mid == null").
-keep class com.retroarch.** { *; }
-keep class com.libretro.** { *; }
