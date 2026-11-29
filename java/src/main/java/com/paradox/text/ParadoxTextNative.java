package com.paradox.text;

import java.nio.ByteBuffer;

/**
 * JNI bindings for the Minecraft text layer of {@code paradox-text} ({@code paradox_text::mc}),
 * implemented by the {@code paradox-text-jni} crate. Render thread only.
 *
 * <p>Byte layouts of {@link #prepare} are documented in {@code paradox-text/src/mc/prepare.rs}
 * ({@code wire}); {@link ParadoxTextEngine} writes and reads them.
 */
public final class ParadoxTextNative {
	private static final boolean READY = load();

	private ParadoxTextNative() {
	}

	public static boolean ready() {
		return READY;
	}

	private static boolean load() {
		ParadoxTextHost host = ParadoxText.host();
		if (host == null) {
			ParadoxText.LOG.warn("paradox-text has no host (ParadoxText.install was not called), vanilla draws text");
			return false;
		}
		try {
			if (!host.loadNatives()) {
				return false;
			}
			int found = nativeVersion();
			int want = ParadoxText.expectedNative();
			if ((found & ~0xFF) != want) {
				ParadoxText.LOG.warn("paradox-text native library is {}.{}.{}, classes are {}, vanilla draws text",
						found >> 16, found >> 8 & 0xFF, found & 0xFF, ParadoxText.VERSION);
				return false;
			}
			return true;
		} catch (Throwable e) {
			ParadoxText.LOG.warn("paradox-text natives unavailable, vanilla draws text: {}", e.toString());
			return false;
		}
	}

	/** Version of the native side, {@code major << 16 | minor << 8 | patch}. */
	public static native int nativeVersion();

	/** The last error of this thread as UTF-8 (a rejected provider, a caught panic), then forgotten; {@code null} if none. */
	public static native byte[] lastError();

	public static native long create();

	public static native void destroy(long handle);

	/** Forgets every font and glyph and clears the atlas. */
	public static native void beginReload(long handle);

	public static native void endReload(long handle);

	/** Id of font {@code name} ({@code minecraft:default}), created if new. */
	public static native int defineFont(long handle, byte[] nameUtf8);

	/** Id of font {@code name}, or 0 (vanilla's missing font set) if no pack defines it. */
	public static native int fontId(long handle, byte[] nameUtf8);

	public static native int addSpace(long handle, int font, int[] codepoints, float[] advances);

	/** {@code grid} is the {@code chars} rows flattened, {@code cols} code points per row. Returns -1 on failure. */
	public static native int addBitmap(long handle, int font, byte[] png, int[] grid, int cols, int height, int ascent);

	/** {@code overrides} holds {@code size_overrides} as {@code from, to, left, right} quadruples. */
	public static native int addUnihex(long handle, int font, byte[] hex, int[] overrides);

	/** A {@code ttf} provider: its code points (minus {@code skip}) stay with vanilla. */
	public static native int addTtf(long handle, int font, byte[] ttf, int[] skip);

	/** Code points of a provider only vanilla can draw. */
	public static native int addDelegate(long handle, int font, int[] codepoints);

	/** A {@code reference} provider: appends every provider of {@code other}. */
	public static native void appendFont(long handle, int font, int other);

	/** Applies a pending atlas reset; returns the atlas epoch. */
	public static native long beginFrame(long handle);

	/**
	 * Prepares one string. Returns the bytes written, {@code -n} if {@code out} needs {@code n} bytes,
	 * -1 for a malformed input, -2 when vanilla must draw the string.
	 */
	public static native int prepare(long handle, ByteBuffer in, int inLength, ByteBuffer out);

	/**
	 * {@link #prepare} on the memory of the two direct buffers: {@code inLength} readable bytes at
	 * address {@code in}, {@code outCapacity} writable bytes at address {@code out}. Same answers.
	 * The native side then asks the JVM nothing about the buffers, which costs several JNI round
	 * trips per buffer on every string. Both addresses must stay valid and distinct for the call.
	 *
	 * <p>The 0.3.0 library does not have it: {@link ParadoxTextEngine} falls back to
	 * {@link #prepare} on the first {@link UnsatisfiedLinkError}.
	 */
	public static native int prepareAt(long handle, long in, int inLength, long out, int outCapacity);

	/** Drains queued glyph pixels; see {@link ParadoxTextAtlas#sync}. */
	public static native int takeUploads(long handle, ByteBuffer header, ByteBuffer pixels);

	/** fonts, providers, glyphs, placed, pages, prepared, delegated. */
	public static native boolean stats(long handle, int[] out);
}
