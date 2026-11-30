package com.paradox.text;

import net.minecraft.locale.Language;
import net.minecraft.network.chat.FormattedText;
import net.minecraft.network.chat.Style;
import net.minecraft.util.FormattedCharSequence;
import net.minecraft.util.StringDecomposer;
import org.jspecify.annotations.Nullable;

import java.util.Arrays;
import java.util.List;
import java.util.Optional;

/**
 * What vanilla worked out about a text before it is drawn, by content, for the main font on the
 * render thread: {@code Font.width}, {@code Font.split} and the text's visual order
 * ({@code Language.getVisualOrder}, the bidi pass every string and every rebuilt component goes
 * through on its way to {@code Font.prepareText}). The debug screen, the tab list, the scoreboard
 * and chat ask all three for the same text on every frame; vanilla looks up every code point's
 * glyph each time, and runs the bidi algorithm over text it reordered the frame before.
 *
 * <p>Values are vanilla's own results, computed once on a miss. Three kinds of key:
 * <ul>
 * <li>A plain string (one unstyled piece of text, which is what every {@code String} overload
 * and most literal components are) is found by {@link String#hashCode} and
 * {@link String#equals} in a {@link PlainTextTable}: its characters are never walked.</li>
 * <li>Any other text by {@link TextHasher}'s content hash: code points and style contents
 * (font, bold and the rest), so equal text in rebuilt components still hits.</li>
 * <li>A sequence this cache handed out ({@link ParadoxSequence}) carries its own width.</li>
 * </ul>
 *
 * <p>A width is a number, and the hash is enough for it. Wrapped lines and visual order carry
 * the text's styles, click and hover events included, so those are only handed to a text that
 * {@link TextSnapshot#same} confirms: equal code points in equal styles.
 *
 * <p>Sequences in visual order are kept for text that repeats: the first frame a text is seen
 * only notes it, the second keeps vanilla's sequence, and from then on every frame gets that
 * one object, which {@link ParadoxTextEngine#prepare} recognises without reading it. A line
 * that changes every frame is never kept, so it does not push out the text that stays.
 *
 * <p>Cleared on every font reload and language change. When the table fills, entries never
 * used after the frame they were made in go first, then entries unused for a while.
 */
public final class TextMeasureCache {
	private static final int CAP = 1 << 14;
	private static final int SLOTS = CAP * 2;
	private static final long SPLIT = 0x5851F42D4C957F2DL;
	private static final long VISUAL = 0x2545F4914F6CDD1DL;
	private static final int STALE_FRAMES = 600;
	/** Frames between two {@link #release} passes, a power of two. */
	private static final int SWEEP_FRAMES = 1024;
	private static final int UNKNOWN = PlainTextTable.UNKNOWN;
	private static final Optional<Boolean> STOP = Optional.of(Boolean.TRUE);
	/**
	 * Widths as objects: the mixins answer {@code Font.width} through a callback that takes an
	 * {@link Integer}, and a width past 127 would be a new one on every call.
	 */
	private static final Integer[] BOXES = new Integer[2048];

	static {
		for (int i = 0; i < BOXES.length; i++) {
			BOXES[i] = i;
		}
	}

	private long[] keys;
	private int[] widths;
	/** A {@link TextSnapshot} with wrapped lines or a sequence in visual order, or nothing. */
	private Object[] values;
	private int[] lengths;
	/** Frame an entry was last used in, and the frame it was made in. */
	private int[] used;
	private int[] born;
	private int size;
	private int frame;
	private int generation = 1;
	private Language language;

	private final TextHasher hasher = new TextHasher();
	/** Visual order is asked for inside {@code Font.split}, between its key and its result. */
	private final TextHasher visualHasher = new TextHasher();
	private final Segments segments = new Segments();
	private final PlainTextTable plain = new PlainTextTable();

	/** The text of the {@link #split} that missed, for {@link #putSplit}. */
	private @Nullable TextSnapshot pendingSplit;
	/** The text of the {@link #visual} that missed and is worth keeping, for {@link #keepVisual}. */
	private @Nullable String pendingPlainVisual;
	private @Nullable TextSnapshot pendingVisual;
	private long pendingVisualKey;
	private int pendingVisualLength;

	public TextMeasureCache() {
		allocate();
	}

	private void allocate() {
		keys = new long[SLOTS];
		widths = new int[SLOTS];
		values = new Object[SLOTS];
		lengths = new int[SLOTS];
		used = new int[SLOTS];
		born = new int[SLOTS];
		size = 0;
	}

	private static Integer box(int width) {
		return width >= 0 && width < BOXES.length ? BOXES[width] : Integer.valueOf(width);
	}

	/** Once per frame: entries are aged in frames. */
	public void nextFrame() {
		frame++;
		if ((frame & (SWEEP_FRAMES - 1)) == 0) {
			release();
		}
	}

	/**
	 * Lets go of what entries unused for {@link #STALE_FRAMES} frames hold: lines and sequences,
	 * and through them the text prepared from them. The entries stay, as texts seen before, so
	 * a table that is never full does not keep a screen closed long ago alive.
	 */
	private void release() {
		if (size != 0) {
			Object[] v = values;
			for (int i = 0; i < v.length; i++) {
				if (v[i] != null && frame - used[i] >= STALE_FRAMES) {
					v[i] = null;
				}
			}
		}
		plain.release(frame);
	}

	private void checkLanguage() {
		Language now = Language.getInstance();
		if (now != language) {
			clear();
			language = now;
		}
	}

	/**
	 * Reads {@code t} piece by piece, as {@code StringDecomposer.iterateFormatted} does. One
	 * unstyled piece is returned as it is, unread; anything else is fed to {@code h} and the
	 * answer is {@code null}.
	 */
	private @Nullable String walk(FormattedText t, TextHasher h) {
		Segments seg = segments;
		h.reset();
		seg.begin(h);
		t.visit(seg, Style.EMPTY);
		int count = seg.count;
		String first = seg.first;
		Style style = seg.firstStyle;
		seg.end();
		if (count != 1) {
			return null;
		}
		if (style == Style.EMPTY) {
			return first;
		}
		StringDecomposer.iterateFormatted(first, style, h);
		return null;
	}

	/**
	 * The string {@code t} amounts to when it is one unstyled piece of text, to look up with
	 * {@link #plainWidth}. Otherwise {@code null}, and {@link #styledKey} is its content key.
	 */
	public @Nullable String plain(FormattedText t) {
		return walk(t, hasher);
	}

	/** Content key of the text {@link #plain} just declined, or 0 when it cannot be keyed. */
	public long styledKey() {
		return done();
	}

	/** Content key of {@code t}, or 0 when it cannot be keyed. */
	public long key(FormattedText t) {
		String s = walk(t, hasher);
		if (s != null) {
			StringDecomposer.iterateFormatted(s, Style.EMPTY, hasher);
		}
		return done();
	}

	public long key(FormattedCharSequence t) {
		hasher.reset();
		t.accept(hasher);
		return done();
	}

	/** Length of the text the last key was made from. */
	public int length() {
		return hasher.length;
	}

	private long done() {
		if (hasher.vanilla) {
			return 0;
		}
		checkLanguage();
		return contentKey(hasher);
	}

	private static long contentKey(TextHasher h) {
		long k = h.hash ^ (long) h.length * 0xC2B2AE3D27D4EB4FL;
		return k == 0 ? 1 : k;
	}

	/** Cached width, or {@code null}. */
	public @Nullable Integer width(long key, int length) {
		int i = find(key, length);
		if (i < 0 || widths[i] == UNKNOWN) {
			return null;
		}
		used[i] = frame;
		return box(widths[i]);
	}

	public void putWidth(long key, int length, int width) {
		int i = slot(key, length);
		widths[i] = width;
		used[i] = frame;
	}

	/** Cached width of the plain string {@code s}, or {@code null}. */
	public @Nullable Integer plainWidth(String s) {
		checkLanguage();
		int i = plain.find(s);
		if (i < 0) {
			return null;
		}
		int w = plain.width(i);
		if (w == UNKNOWN) {
			return null;
		}
		plain.touch(i, frame);
		return box(w);
	}

	public void putPlainWidth(String s, int width) {
		int i = plain.slot(s, frame);
		plain.width(i, width);
		plain.touch(i, frame);
	}

	/** Whether {@code t} is a sequence this cache handed out: it keeps its own width. */
	public boolean handedOut(FormattedCharSequence t) {
		return t instanceof ParadoxSequence;
	}

	/** Width kept on a sequence this cache handed out, or {@code null}. */
	public @Nullable Integer sequenceWidth(FormattedCharSequence t) {
		ParadoxSequence s = (ParadoxSequence) t;
		return s.widthGeneration == generation ? box(s.width) : null;
	}

	/**
	 * Keeps vanilla's width for what a width lookup missed on: a plain string, or a sequence
	 * this cache handed out.
	 */
	public void putTargetWidth(Object target, int width) {
		if (target instanceof ParadoxSequence s) {
			s.width = width;
			s.widthGeneration = generation;
		} else if (target instanceof String s) {
			putPlainWidth(s, width);
		}
	}

	/**
	 * Cached lines of the text {@code key} was just made from, wrapped at {@code maxWidth}; or
	 * {@code null}, and then {@link #putSplit} takes vanilla's lines for that same text.
	 */
	@SuppressWarnings("unchecked")
	public @Nullable List<FormattedCharSequence> split(long key, int length, int maxWidth) {
		pendingSplit = null;
		TextHasher h = hasher;
		int i = find(splitKey(key, maxWidth), length);
		if (i >= 0 && values[i] instanceof TextSnapshot kept && kept.same(h.glyphs, h.styles, h.length)) {
			used[i] = frame;
			return (List<FormattedCharSequence>) kept.value;
		}
		pendingSplit = new TextSnapshot(h.glyphs, h.styles, h.length, h.styleCount);
		return null;
	}

	/**
	 * Keeps vanilla's lines for the text {@link #split} just missed on.
	 *
	 * @return the lines to hand to the caller: the same glyphs and styles as {@code lines}, as
	 *         sequences that are recognised when they are measured and drawn
	 */
	public List<FormattedCharSequence> putSplit(long key, int length, int maxWidth, List<FormattedCharSequence> lines) {
		TextSnapshot text = pendingSplit;
		pendingSplit = null;
		if (text == null) {
			return lines;
		}
		FormattedCharSequence[] kept = new FormattedCharSequence[lines.size()];
		for (int n = 0; n < kept.length; n++) {
			FormattedCharSequence line = ParadoxSequence.of(lines.get(n));
			if (line == null) {
				return lines;
			}
			kept[n] = line;
		}
		List<FormattedCharSequence> list = List.of(kept);
		text.value = list;
		int i = slot(splitKey(key, maxWidth), length);
		values[i] = text;
		used[i] = frame;
		return list;
	}

	private static long splitKey(long key, int maxWidth) {
		long k = (key ^ SPLIT) + maxWidth * 0x9E3779B97F4A7C15L;
		return k == 0 ? 1 : k;
	}

	/**
	 * The sequence kept for {@code text} in visual order, or {@code null}: then vanilla reorders
	 * the text and {@link #keepVisual} is told the result.
	 */
	public @Nullable FormattedCharSequence visual(FormattedText text) {
		pendingPlainVisual = null;
		pendingVisual = null;
		checkLanguage();
		TextHasher h = visualHasher;
		String s = walk(text, h);
		if (s != null) {
			int i = plain.find(s);
			if (i < 0) {
				plain.slot(s, frame);
				return null;
			}
			Object kept = plain.kept(i);
			boolean repeats = plain.seenBefore(i, frame);
			plain.touch(i, frame);
			if (kept != null) {
				return (FormattedCharSequence) kept;
			}
			if (repeats) {
				pendingPlainVisual = s;
			}
			return null;
		}
		if (h.vanilla || h.length == 0) {
			return null;
		}
		long key = contentKey(h) ^ VISUAL;
		if (key == 0) {
			key = 1;
		}
		int i = find(key, h.length);
		if (i < 0) {
			slot(key, h.length);
			return null;
		}
		boolean repeats = born[i] != frame;
		used[i] = frame;
		if (values[i] instanceof TextSnapshot kept && kept.same(h.glyphs, h.styles, h.length)) {
			return (FormattedCharSequence) kept.value;
		}
		if (repeats) {
			pendingVisual = new TextSnapshot(h.glyphs, h.styles, h.length, h.styleCount);
			pendingVisualKey = key;
			pendingVisualLength = h.length;
		}
		return null;
	}

	/**
	 * Vanilla's visual order for the text {@link #visual} just missed on. It is kept if the text
	 * was seen in an earlier frame.
	 *
	 * @return the sequence to hand to the caller in its place (kept or not, it remembers what it
	 *         is prepared to, for a caller that holds on to it), or {@code null} to leave
	 *         vanilla's as it is
	 */
	public @Nullable FormattedCharSequence keepVisual(@Nullable FormattedCharSequence result) {
		String s = pendingPlainVisual;
		TextSnapshot text = pendingVisual;
		pendingPlainVisual = null;
		pendingVisual = null;
		FormattedCharSequence kept = ParadoxSequence.of(result);
		if (!(kept instanceof ParadoxSequence)) {
			return null;
		}
		if (s != null) {
			int i = plain.slot(s, frame);
			plain.keep(i, kept);
			plain.touch(i, frame);
		} else if (text != null) {
			text.value = kept;
			int i = slot(pendingVisualKey, pendingVisualLength);
			values[i] = text;
			used[i] = frame;
		}
		return kept;
	}

	private int find(long key, int length) {
		long[] k = keys;
		int mask = k.length - 1;
		for (int i = (int) (key ^ (key >>> 32)) & mask; ; i = (i + 1) & mask) {
			long e = k[i];
			if (e == 0) {
				return -1;
			}
			if (e == key && lengths[i] == length) {
				return i;
			}
		}
	}

	/** Index of the entry, made in this frame with nothing known if it is new. */
	private int slot(long key, int length) {
		int i = find(key, length);
		if (i >= 0) {
			return i;
		}
		if (size >= CAP) {
			evict();
		}
		i = free(key);
		keys[i] = key;
		lengths[i] = length;
		widths[i] = UNKNOWN;
		values[i] = null;
		used[i] = frame;
		born[i] = frame;
		size++;
		return i;
	}

	private int free(long key) {
		long[] k = keys;
		int mask = k.length - 1;
		int i = (int) (key ^ (key >>> 32)) & mask;
		while (k[i] != 0) {
			i = (i + 1) & mask;
		}
		return i;
	}

	/**
	 * Makes room. First what is live stays: used within {@link #STALE_FRAMES} frames, and either
	 * used again after the frame it was made in or made just now. If that is still most of the
	 * table, only what this frame used; failing that, nothing.
	 */
	private void evict() {
		long[] k = keys;
		int[] w = widths;
		Object[] v = values;
		int[] l = lengths;
		int[] u = used;
		int[] b = born;
		for (int rule = 0; rule < 2; rule++) {
			allocate();
			for (int i = 0; i < k.length; i++) {
				if (k[i] == 0) {
					continue;
				}
				boolean keep = rule == 0
						? frame - u[i] < STALE_FRAMES && (u[i] != b[i] || frame - b[i] < 2)
						: u[i] == frame;
				if (keep) {
					int at = free(k[i]);
					keys[at] = k[i];
					widths[at] = w[i];
					values[at] = v[i];
					lengths[at] = l[i];
					used[at] = u[i];
					born[at] = b[i];
					size++;
				}
			}
			if (size <= CAP / 2) {
				return;
			}
		}
		allocate();
	}

	/**
	 * Forgets everything. The generation moves with it, so a width kept on a sequence handed out
	 * before (other fonts, another language) is measured again.
	 */
	void clear() {
		if (size != 0) {
			Arrays.fill(keys, 0);
			Arrays.fill(values, null);
			size = 0;
		}
		plain.clear();
		pendingSplit = null;
		pendingPlainVisual = null;
		pendingVisual = null;
		generation++;
		if (generation == 0) {
			generation = 1;
		}
	}

	/** The pieces of a {@code FormattedText}, fed to a {@link TextHasher} from the second on. */
	private static final class Segments implements FormattedText.StyledContentConsumer<Boolean> {
		int count;
		@Nullable String first;
		@Nullable Style firstStyle;
		private @Nullable TextHasher hasher;

		void begin(TextHasher h) {
			count = 0;
			first = null;
			firstStyle = null;
			hasher = h;
		}

		void end() {
			first = null;
			firstStyle = null;
			hasher = null;
		}

		@Override
		public Optional<Boolean> accept(Style style, String text) {
			int n = count++;
			if (n == 0) {
				first = text;
				firstStyle = style;
				return Optional.empty();
			}
			TextHasher h = hasher;
			if (n == 1 && !StringDecomposer.iterateFormatted(first, firstStyle, h)) {
				return STOP;
			}
			return StringDecomposer.iterateFormatted(text, style, h) ? Optional.empty() : STOP;
		}
	}
}
