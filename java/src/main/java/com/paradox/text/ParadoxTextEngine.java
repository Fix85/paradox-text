package com.paradox.text;

import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.Font;
import net.minecraft.locale.Language;
import net.minecraft.resources.Identifier;
import net.minecraft.util.FormattedCharSequence;
import org.jspecify.annotations.Nullable;
import org.lwjgl.system.MemoryUtil;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.FloatBuffer;
import java.nio.IntBuffer;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.Map;

/**
 * The game's text, prepared by {@code paradox-text} instead of {@code Font.PreparedTextBuilder}.
 *
 * <p>{@code Font.prepareText} is the single place every string goes through before it is drawn:
 * GUI screens, HUD, chat, tab list, scoreboard, tooltips (via {@code GuiTextRenderState}), and name
 * tags, signs and text displays in the world ({@code TextFeatureRenderer},
 * {@code NameTagFeatureRenderer}). {@code FontPrepareTextMixin} asks {@link #prepare} first; a
 * {@code null} answer lets vanilla prepare the string as usual.
 *
 * <p>The native side mirrors vanilla's fonts (see {@link ParadoxFontSync}) and reproduces its glyph
 * geometry formula for formula, so the quads match vanilla's; what differs is the cost. Width
 * measurement stays vanilla's own: its {@code FontSet} reads the same pack data, so widths agree by
 * construction.
 */
public final class ParadoxTextEngine {
	public static final Identifier DEFAULT_FONT = Identifier.withDefaultNamespace("default");

	/** {@code -Dparadox.text.vanilla=true}: leave every string to vanilla, to compare pixels and cost. */
	public static final boolean FORCE_VANILLA = Boolean.getBoolean("paradox.text.vanilla");

	private static final ParadoxTextEngine INSTANCE = new ParadoxTextEngine();

	private long handle;
	private boolean initialized;
	private boolean failed;
	private boolean fontsReady;

	private final ParadoxTextAtlas atlas = new ParadoxTextAtlas();
	private final PreparedTextCache cache = new PreparedTextCache();
	private final Map<Identifier, Integer> fontIds = new HashMap<>();
	/** The font asked for last and its id: the styles of a string mostly share one font object. */
	private @Nullable Identifier lastFont;
	private int lastFontId;
	private TextEncoder encoder;
	private final TextHasher hasher = new TextHasher();
	private final TextMeasureCache measures = new TextMeasureCache();
	private ByteBuffer out;
	/** Address of {@link #out} and views of all of it, renewed with the buffer. */
	private long outAddress;
	private IntBuffer outInts;
	private FloatBuffer outFloats;
	/** Cleared when the native library turns out to predate {@link ParadoxTextNative#prepareAt}. */
	private boolean prepareAt = true;

	/** Per-string timing for the comparison report ({@code -Dparadox.text.stats=true}); off in play. */
	public static boolean timing = Boolean.getBoolean("paradox.text.stats");

	private long statNanos, statCalls, statHits, statNative, statVanilla, vanillaNanos, vanillaCalls;
	private boolean bypass;
	/** Between {@link #beginFrame} and {@link #endFrame}: the frame is being built. */
	private boolean inFrame;
	private long frames;
	/** The thread that renders frames; the native session is only ever used from it. */
	private Thread renderThread;

	private ParadoxTextEngine() {
	}

	public static ParadoxTextEngine get() {
		return INSTANCE;
	}

	public boolean isAvailable() {
		if (FORCE_VANILLA || !ParadoxTextNative.ready()) {
			return false;
		}
		ensureInit();
		return handle != 0;
	}

	private void ensureInit() {
		if (initialized || failed) {
			return;
		}
		initialized = true;
		try {
			handle = ParadoxTextNative.create();
		} catch (Throwable e) {
			handle = 0;
			failed = true;
			ParadoxText.LOG.warn("paradox-text unavailable, vanilla draws text: {}", e.toString());
			return;
		}
		if (handle == 0) {
			failed = true;
			return;
		}
		encoder = new TextEncoder(this);
		allocateOut(64 * 1024);
	}

	private void allocateOut(int bytes) {
		out = MemoryUtil.memAlloc(bytes).order(ByteOrder.LITTLE_ENDIAN);
		outAddress = MemoryUtil.memAddress(out);
		outInts = out.asIntBuffer();
		outFloats = out.asFloatBuffer();
	}

	long handle() {
		ensureInit();
		return handle;
	}

	/** Called by {@link ParadoxFontSync} around a reload. */
	void onReload(boolean ok) {
		fontIds.clear();
		lastFont = null;
		cache.clear();
		measures.clear();
		fontsReady = ok;
	}

	int fontId(Identifier id) {
		if (id == lastFont) {
			return lastFontId;
		}
		Integer cached = fontIds.get(id);
		int v;
		if (cached != null) {
			v = cached;
		} else {
			v = ParadoxTextNative.fontId(handle, id.toString().getBytes(StandardCharsets.UTF_8));
			fontIds.put(id, v);
		}
		lastFont = id;
		lastFontId = v;
		return v;
	}

	/** Once per frame, before anything is prepared: applies a pending atlas reset. */
	public void beginFrame() {
		frames++;
		renderThread = Thread.currentThread();
		if (handle == 0 || !fontsReady) {
			return;
		}
		cache.observeEpoch(ParadoxTextNative.beginFrame(handle));
		cache.nextFrame();
		measures.nextFrame();
		inFrame = true;
	}

	/** Once per frame, after everything was drawn. */
	public void endFrame() {
		inFrame = false;
	}

	/**
	 * Prepares {@code text} like {@code font.prepareText(text, x, y, color, dropShadow, false, bg)}.
	 *
	 * @return the prepared text, or {@code null} to let vanilla prepare it (another font object, a
	 *         sprite or player-head font, a {@code ttf} glyph, an atlas that is full until next frame)
	 */
	public Font.@Nullable PreparedText prepare(Font font, FormattedCharSequence text, float x, float y,
			int color, boolean dropShadow, int background) {
		if (!fontsReady || handle == 0 || text == null || bypass || Thread.currentThread() != renderThread) {
			return null;
		}
		Minecraft mc = Minecraft.getInstance();
		// Only the main font: the fishy-filtering font (signs) and fonts of other mods stay vanilla.
		if (mc == null || font != mc.font) {
			return null;
		}
		if (!timing) {
			return prepare0(text, x, y, color, dropShadow, background);
		}
		long t0 = System.nanoTime();
		try {
			return prepare0(text, x, y, color, dropShadow, background);
		} finally {
			statNanos += System.nanoTime() - t0;
			statCalls++;
		}
	}

	private Font.@Nullable PreparedText prepare0(FormattedCharSequence text, float x, float y,
			int color, boolean dropShadow, int background) {
		// A sequence the caches handed out is the same object on every frame its text repeats, and
		// keeps what it was prepared to: the usual answer for HUD text is right here.
		ParadoxSequence seq = text instanceof ParadoxSequence s ? s : null;
		if (seq != null && seq.preparedFor(cache.generation(), color, background, dropShadow)) {
			statHits++;
			ParadoxPreparedText kept = seq.prepared;
			if (kept == null) {
				statVanilla++;
				return null;
			}
			if (!kept.isAt(x, y)) {
				kept = kept.at(x, y);
				seq.prepared = kept;
			}
			return kept;
		}

		TextHasher h = hasher;
		boolean walked = seq == null || !seq.hashed;
		long hash;
		int length;
		boolean vanilla;
		boolean obfuscated;
		if (walked) {
			h.reset();
			text.accept(h);
			hash = h.hash;
			length = h.length;
			vanilla = h.vanilla;
			obfuscated = h.obfuscated;
			if (seq != null) {
				seq.remember(hash, length, vanilla, obfuscated);
			}
		} else {
			hash = seq.hash;
			length = seq.length;
			vanilla = seq.vanilla;
			obfuscated = seq.obfuscated;
		}
		if (vanilla) {
			statVanilla++;
			if (seq != null) {
				seq.keep(null, cache.generation(), color, background, dropShadow);
			}
			return null;
		}
		long key = 0;
		if (!obfuscated) {
			key = PreparedTextCache.key(hash, length, color, background, dropShadow);
			Object hit = cache.get(key, length, color, background);
			if (hit != null) {
				statHits++;
				if (hit == PreparedTextCache.VANILLA) {
					statVanilla++;
					if (seq != null) {
						seq.keep(null, cache.generation(), color, background, dropShadow);
					}
					return null;
				}
				ParadoxPreparedText prepared = new ParadoxPreparedText((TextGeometry) hit, atlas, x, y);
				if (seq != null) {
					seq.keep(prepared, cache.generation(), color, background, dropShadow);
				}
				return prepared;
			}
		}

		// The native side needs the code points and styles themselves.
		if (!walked) {
			h.reset();
			text.accept(h);
		}
		TextEncoder enc = encoder;
		int inLength = enc.encode(h, color, dropShadow, background);
		int written;
		while (true) {
			written = prepareNative(enc, inLength);
			if (written >= 0 || written == -1 || written == -2) {
				break;
			}
			int grown = Math.max(-written, out.capacity() * 2);
			MemoryUtil.memFree(out);
			allocateOut(grown);
		}
		statNative++;
		if (written < 0) {
			// -2: a glyph only vanilla has. An atlas that filled up resets next frame, and the epoch
			// change then drops this verdict with everything else.
			if (written == -2 && key != 0) {
				cache.put(key, length, color, background, PreparedTextCache.VANILLA);
				if (seq != null) {
					seq.keep(null, cache.generation(), color, background, dropShadow);
				}
			}
			statVanilla++;
			return null;
		}
		if (TextGeometry.uploadsPending(out)) {
			atlas.sync(handle);
		}
		cache.observeEpoch(TextGeometry.epochOf(out));
		TextGeometry geometry = TextGeometry.read(outInts, outFloats);
		ParadoxPreparedText prepared = new ParadoxPreparedText(geometry, atlas, x, y);
		if (key != 0 && !geometry.volatileText) {
			cache.put(key, length, color, background, geometry);
			if (seq != null) {
				seq.keep(prepared, cache.generation(), color, background, dropShadow);
			}
		}
		return prepared;
	}

	/** The native call for the encoded string, on buffer addresses when the library takes them. */
	private int prepareNative(TextEncoder enc, int inLength) {
		if (prepareAt) {
			try {
				return ParadoxTextNative.prepareAt(handle, enc.address, inLength, outAddress, out.capacity());
			} catch (UnsatisfiedLinkError e) {
				// A library of an earlier patch release: it has the entry point that takes the buffers.
				prepareAt = false;
			}
		}
		return ParadoxTextNative.prepare(handle, enc.buf, inLength, out);
	}

	/**
	 * Leaves every string to vanilla while set, without touching fonts or caches: the A/B switch the
	 * pack-text smoke uses to compare both renderers in one session.
	 */
	public void setBypass(boolean bypass) {
		this.bypass = bypass;
	}

	/**
	 * The measure cache when it may answer for {@code font}: the main font, on the render thread,
	 * with paradox-text active. {@code null} otherwise (then vanilla measures as usual).
	 */
	public @Nullable TextMeasureCache measures(Font font) {
		if (!fontsReady || bypass || Thread.currentThread() != renderThread) {
			return null;
		}
		Minecraft mc = Minecraft.getInstance();
		return mc != null && font == mc.font ? measures : null;
	}

	/**
	 * The measure cache when it may answer {@code language.getVisualOrder}: while a frame is being
	 * built on the render thread, for the language in use, with paradox-text active. Text that is
	 * reordered outside a frame (a chat line as it arrives, a screen being laid out) is worked
	 * out once and kept by its owner, so it stays vanilla's own.
	 */
	public @Nullable TextMeasureCache visuals(Object language) {
		if (!inFrame || !fontsReady || bypass || Thread.currentThread() != renderThread
				|| language != Language.getInstance()) {
			return null;
		}
		return measures;
	}

	/** Drops cached strings so the next prepares go native (benchmarks of the miss path). */
	public void clearCacheForBench() {
		cache.clear();
	}

	/** Frames rendered since start (for frame-cost measurements). */
	public long frames() {
		return frames;
	}

	public boolean active() {
		return fontsReady && handle != 0 && !bypass;
	}

	/** Time spent in vanilla's own {@code prepareText}, for the comparison report. */
	public void recordVanilla(long nanos) {
		vanillaNanos += nanos;
		vanillaCalls++;
	}

	/** One line of counters since the last call, for the pack-text smoke and benchmarks. */
	public String takeStats() {
		String line;
		if (statCalls == 0 && vanillaCalls > 0) {
			line = String.format("vanilla prepareText: %d strings, %.3f ms total, %.2f us per string",
					vanillaCalls, vanillaNanos / 1.0e6, vanillaNanos / 1000.0 / vanillaCalls);
		} else {
			line = String.format("paradox prepareText: %d strings, %d cache hits, %d native, %d left to vanilla,"
							+ " %.3f ms total, %.2f us per string, cache %d entries, %d atlas pages",
					statCalls, statHits, statNative, statVanilla, statNanos / 1.0e6,
					statCalls == 0 ? 0.0 : statNanos / 1000.0 / statCalls, cache.size(), atlas.pageCount());
			if (vanillaCalls > 0) {
				line += String.format("; vanilla fallback %d strings, %.3f ms", vanillaCalls, vanillaNanos / 1.0e6);
			}
		}
		statNanos = statCalls = statHits = statNative = statVanilla = vanillaNanos = vanillaCalls = 0;
		return line;
	}

	/** Native counters: fonts, providers, glyphs, placed, pages, prepared, delegated. */
	public int[] nativeStats() {
		int[] v = new int[7];
		if (handle != 0) {
			ParadoxTextNative.stats(handle, v);
		}
		return v;
	}
}
