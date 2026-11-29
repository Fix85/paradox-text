package com.paradox.text;

import net.minecraft.network.chat.FontDescription;
import net.minecraft.network.chat.Style;
import net.minecraft.network.chat.TextColor;
import net.minecraft.resources.Identifier;
import net.minecraft.util.ARGB;
import org.lwjgl.system.MemoryUtil;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/**
 * Cache misses only: turns what {@link TextHasher} recorded into the native input (header, code
 * points with style indices, style table; see {@code wire} in {@code paradox-text/src/mc/prepare.rs}).
 *
 * <p>Styles are resolved exactly as {@code Font.PreparedTextBuilder} does it
 * ({@code getTextColor}, {@code getShadowColor}), so the native side never needs to know about
 * {@code Style}.
 */
final class TextEncoder {
	static final int HEADER = 16;

	private final ParadoxTextEngine engine;
	ByteBuffer buf;
	private int[] styleData = new int[64];

	TextEncoder(ParadoxTextEngine engine) {
		this.engine = engine;
		this.buf = MemoryUtil.memAlloc(16 * 1024).order(ByteOrder.LITTLE_ENDIAN);
	}

	/** Writes the input for the recorded text. Returns its length in bytes. */
	int encode(TextHasher h, int color, boolean dropShadow, int background) {
		int styles = h.styleCount;
		if (styles * 4 > styleData.length) {
			styleData = new int[Math.max(styles * 4, styleData.length * 2)];
		}
		for (int i = 0; i < styles; i++) {
			resolve(h.styles[i], color, dropShadow, styleData, i * 4);
		}
		int glyphInts = h.length * 2;
		int end = HEADER + (glyphInts + styles * 4) * 4;
		if (end > buf.capacity()) {
			MemoryUtil.memFree(buf);
			buf = MemoryUtil.memAlloc(Math.max(end, buf.capacity() * 2)).order(ByteOrder.LITTLE_ENDIAN);
		}
		buf.putInt(0, h.length);
		buf.putInt(4, styles);
		buf.putInt(8, background);
		buf.putInt(12, 0);
		buf.position(HEADER);
		var ints = buf.asIntBuffer();
		ints.put(h.glyphs, 0, glyphInts);
		ints.put(styleData, 0, styles * 4);
		buf.position(0);
		return end;
	}

	private void resolve(Style style, int baseColor, boolean dropShadow, int[] out, int o) {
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
		out[o] = engine.fontId(id);
		out[o + 1] = textColor;
		out[o + 2] = shadowColor;
		out[o + 3] = (style.isBold() ? 1 : 0) | (style.isItalic() ? 2 : 0) | (style.isUnderlined() ? 4 : 0)
				| (style.isStrikethrough() ? 8 : 0) | (style.isObfuscated() ? 16 : 0);
	}
}
