package com.paradox.text;

import net.minecraft.network.chat.FontDescription;
import net.minecraft.network.chat.Style;
import net.minecraft.network.chat.TextColor;
import net.minecraft.resources.Identifier;
import net.minecraft.util.ARGB;
import org.lwjgl.system.MemoryUtil;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.IntBuffer;

/**
 * Cache misses only: turns what {@link TextHasher} recorded into the native input (header, code
 * points with style indices, style table; see {@code wire} in {@code paradox-text/src/mc/prepare.rs}).
 *
 * <p>Styles are resolved exactly as {@code Font.PreparedTextBuilder} does it
 * ({@code getTextColor}, {@code getShadowColor}), so the native side never needs to know about
 * {@code Style}.
 *
 * <p>Every field of the input is a four-byte word, so it is written through one {@link IntBuffer}
 * view of the buffer, made when the buffer is: encoding a string allocates nothing.
 */
final class TextEncoder {
	static final int HEADER = 16;

	private final ParadoxTextEngine engine;
	ByteBuffer buf;
	/** Address of {@link #buf}, for {@link ParadoxTextNative#prepareAt}. */
	long address;
	/** All of {@link #buf} as little-endian ints. */
	private IntBuffer ints;

	TextEncoder(ParadoxTextEngine engine) {
		this.engine = engine;
		allocate(16 * 1024);
	}

	private void allocate(int bytes) {
		buf = MemoryUtil.memAlloc(bytes).order(ByteOrder.LITTLE_ENDIAN);
		address = MemoryUtil.memAddress(buf);
		ints = buf.asIntBuffer();
	}

	/** Writes the input for the recorded text. Returns its length in bytes. */
	int encode(TextHasher h, int color, boolean dropShadow, int background) {
		int styles = h.styleCount;
		int glyphInts = h.length * 2;
		int end = HEADER + (glyphInts + styles * 4) * 4;
		if (end > buf.capacity()) {
			int grown = Math.max(end, buf.capacity() * 2);
			MemoryUtil.memFree(buf);
			allocate(grown);
		}
		IntBuffer out = ints;
		out.put(0, h.length);
		out.put(1, styles);
		out.put(2, background);
		out.put(3, 0);
		int at = HEADER / 4;
		out.put(at, h.glyphs, 0, glyphInts);
		at += glyphInts;
		Style[] table = h.styles;
		for (int i = 0; i < styles; i++, at += 4) {
			resolve(table[i], color, dropShadow, out, at);
		}
		return end;
	}

	private void resolve(Style style, int baseColor, boolean dropShadow, IntBuffer out, int o) {
		FontDescription font = style.getFont();
		Identifier id = font instanceof FontDescription.Resource res ? res.id() : ParadoxTextEngine.DEFAULT_FONT;
		TextColor tc = style.getColor();
		int textColor = tc != null ? ARGB.color(ARGB.alpha(baseColor), tc.getValue()) : baseColor;
		int shadowColor;
		Integer sc = style.getShadowColor();
		if (sc != null) {
			float a = ARGB.alphaFloat(textColor);
			shadowColor = a != 1.0f ? ARGB.color(ARGB.as8BitChannel(a * ARGB.alphaFloat(sc)), sc) : sc;
		} else {
			shadowColor = dropShadow ? ARGB.scaleRGB(textColor, 0.25f) : 0;
		}
		out.put(o, engine.fontId(id));
		out.put(o + 1, textColor);
		out.put(o + 2, shadowColor);
		out.put(o + 3, (style.isBold() ? 1 : 0) | (style.isItalic() ? 2 : 0) | (style.isUnderlined() ? 4 : 0)
				| (style.isStrikethrough() ? 8 : 0) | (style.isObfuscated() ? 16 : 0));
	}
}
