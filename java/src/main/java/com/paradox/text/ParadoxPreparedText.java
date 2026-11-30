package com.paradox.text;

import com.mojang.blaze3d.pipeline.RenderPipeline;
import com.mojang.blaze3d.textures.GpuTextureView;
import com.mojang.blaze3d.vertex.VertexConsumer;
import net.minecraft.client.gui.Font;
import net.minecraft.client.gui.font.TextRenderable;
import net.minecraft.client.gui.navigation.ScreenRectangle;
import net.minecraft.client.renderer.rendertype.RenderType;
import net.minecraft.util.Mth;
import org.joml.Matrix4fc;
import org.jspecify.annotations.Nullable;

/**
 * What {@code Font.prepareText} returns when {@code paradox-text} drew the string: a cached
 * {@link TextGeometry} placed at the requested origin.
 *
 * <p>{@link #visit} hands the visitor one {@link TextRenderable} per atlas page run instead of one
 * object per glyph. Vanilla's GUI renderer wraps each in a {@code GlyphRenderState} (pipeline
 * {@code GUI_TEXT}, NEAREST sampler) and the world text renderer asks it for the render type of
 * its display mode, so both draw paths stay vanilla's; only the vertex source is ours.
 *
 * <p>A string usually draws from a single page, and then this object is that page's renderable
 * too: a cache hit costs this one allocation, drawn or not. Only a string that spans pages gets a
 * {@link Run} per page.
 *
 * <p>Nothing here changes once it is worked out, so text that is drawn again at the same place
 * (a {@link ParadoxSequence} keeps what it was prepared to) is this very object again, with the
 * bounds and page runs it already has: such a frame allocates nothing for it.
 */
final class ParadoxPreparedText implements Font.PreparedText, TextRenderable {
	private final TextGeometry geometry;
	private final ParadoxTextAtlas atlas;
	private final float x;
	private final float y;
	/** {@link #bounds()} once asked for; {@code null} is an answer too, hence the flag. */
	private @Nullable ScreenRectangle bounds;
	private boolean boundsKnown;
	/** The page runs of a string that spans pages, once visited. */
	private Run @Nullable [] pages;

	ParadoxPreparedText(TextGeometry geometry, ParadoxTextAtlas atlas, float x, float y) {
		this.geometry = geometry;
		this.atlas = atlas;
		this.x = x;
		this.y = y;
	}

	/** Whether this is the text at exactly ({@code x}, {@code y}), to the bit. */
	boolean isAt(float x, float y) {
		return Float.floatToRawIntBits(this.x) == Float.floatToRawIntBits(x)
				&& Float.floatToRawIntBits(this.y) == Float.floatToRawIntBits(y);
	}

	/** The same text at another origin. */
	ParadoxPreparedText at(float x, float y) {
		return new ParadoxPreparedText(geometry, atlas, x, y);
	}

	@Override
	public void visit(Font.GlyphVisitor visitor) {
		int[] runs = geometry.runs;
		if (runs.length == 2) {
			visitor.acceptEffect(this);
			return;
		}
		Run[] pages = this.pages;
		if (pages == null) {
			pages = new Run[runs.length / 2];
			int start = 0;
			for (int i = 0; i < pages.length; i++) {
				int end = runs[i * 2 + 1];
				pages[i] = new Run(geometry, atlas.page(runs[i * 2]), start, end, x, y);
				start = end;
			}
			this.pages = pages;
		}
		for (Run run : pages) {
			visitor.acceptEffect(run);
		}
	}

	@Override
	public @Nullable ScreenRectangle bounds() {
		if (!boundsKnown) {
			bounds = computeBounds();
			boundsKnown = true;
		}
		return bounds;
	}

	private @Nullable ScreenRectangle computeBounds() {
		if (!geometry.hasBounds) {
			return null;
		}
		float l = x + geometry.left;
		float t = y + geometry.top;
		float r = x + geometry.right;
		float b = y + geometry.bottom;
		if (l >= r || t >= b) {
			return null;
		}
		int fl = Mth.floor(l);
		int ft = Mth.floor(t);
		return new ScreenRectangle(fl, ft, Mth.ceil(r) - fl, Mth.ceil(b) - ft);
	}

	/** The page of the only run; {@link #visit} hands this object out for a single run only. */
	private ParadoxTextAtlas.Page page() {
		return atlas.page(geometry.runs[0]);
	}

	@Override
	public void render(Matrix4fc pose, VertexConsumer out, int light, boolean flat) {
		renderQuads(geometry, 0, geometry.runs[1], x, y, pose, out, light, flat);
	}

	@Override
	public RenderType renderType(Font.DisplayMode mode) {
		return page().renderTypes.select(mode);
	}

	@Override
	public GpuTextureView textureView() {
		return page().view();
	}

	@Override
	public RenderPipeline guiPipeline() {
		return page().renderTypes.guiPipeline();
	}

	@Override
	public float left() {
		return x + geometry.left;
	}

	@Override
	public float top() {
		return y + geometry.top;
	}

	@Override
	public float right() {
		return x + geometry.right;
	}

	@Override
	public float bottom() {
		return y + geometry.bottom;
	}

	/** Quads {@code from..to} of {@code g} at origin ({@code ox}, {@code oy}), written with vanilla's vertex formulas. */
	private static void renderQuads(TextGeometry g, int from, int to, float ox, float oy,
			Matrix4fc pose, VertexConsumer out, int light, boolean flat) {
		float[] f = g.floats;
		int[] n = g.ints;
		// A pose that only translates (the usual GUI case): pose * (x, y, z) is (x + tx, y + ty,
		// z + tz) exactly, since 1 * x and 0 * y are exact. Skip the matrix per vertex then.
		if (pose.m00() == 1.0f && pose.m11() == 1.0f && pose.m22() == 1.0f && pose.m33() == 1.0f
				&& pose.m01() == 0.0f && pose.m02() == 0.0f && pose.m03() == 0.0f
				&& pose.m10() == 0.0f && pose.m12() == 0.0f && pose.m13() == 0.0f
				&& pose.m20() == 0.0f && pose.m21() == 0.0f && pose.m23() == 0.0f) {
			renderTranslated(from, to, ox, oy, pose.m30(), pose.m31(), pose.m32(), out, light, flat, f, n);
			return;
		}
		for (int i = from; i < to; i++) {
			int o = i * TextGeometry.FLOATS;
			int color = n[i * TextGeometry.INTS];
			int flags = n[i * TextGeometry.INTS + 1];
			float z = flat ? 0.0f : f[o + 10];
			if ((flags & TextGeometry.F_EFFECT) != 0) {
				effect(out, pose, f, o, ox, oy, z, color, light);
			} else {
				glyph(out, pose, f, o, ox, oy, z, color, flags, light);
			}
		}
	}

	private static void renderTranslated(int from, int to, float ox, float oy, float tx, float ty, float tz,
			VertexConsumer out, int light, boolean flat, float[] f, int[] n) {
		for (int i = from; i < to; i++) {
			int o = i * TextGeometry.FLOATS;
			int color = n[i * TextGeometry.INTS];
			int flags = n[i * TextGeometry.INTS + 1];
			float z = (flat ? 0.0f : f[o + 10]) + tz;
			if ((flags & TextGeometry.F_EFFECT) != 0) {
				float off = f[o + 4];
				float x0 = ox + f[o] + off + tx;
				float y0 = oy + f[o + 1] + off + ty;
				float x1 = ox + f[o + 2] + off + tx;
				float y1 = oy + f[o + 3] + off + ty;
				quad(out, x0, y1, x1, y1, x1, y0, x0, y0, z, color, f[o + 6], f[o + 7], f[o + 8], f[o + 9], light);
			} else {
				translatedGlyph(out, f, o, ox, oy, tx, ty, z, color, flags, light);
			}
		}
	}

	private static void translatedGlyph(VertexConsumer out, float[] f, int o, float ox, float oy,
			float tx, float ty, float z, int color, int flags, int light) {
		float px = ox + f[o];
		float py = oy + f[o + 1];
		float up = f[o + 4];
		float down = f[o + 5];
		float x0 = px + f[o + 2];
		float x1 = px + f[o + 3];
		float y0 = py + up;
		float y1 = py + down;
		boolean italic = (flags & TextGeometry.F_ITALIC) != 0;
		float top = italic ? 1.0f - 0.25f * up : 0.0f;
		float bottom = italic ? 1.0f - 0.25f * down : 0.0f;
		float e = (flags & TextGeometry.F_EXTRA) != 0 ? 0.1f : 0.0f;
		quad(out, x0 + top - e + tx, y0 - e + ty, x0 + bottom - e + tx, y1 + e + ty,
				x1 + bottom + e + tx, y1 + e + ty, x1 + top + e + tx, y0 - e + ty, z, color,
				f[o + 6], f[o + 7], f[o + 8], f[o + 9], light);
	}

	/** Four vertices; for glyphs the uv order is (u0,v0) (u0,v1) (u1,v1) (u1,v0), as vanilla. */
	private static void quad(VertexConsumer out, float ax, float ay, float bx, float by, float cx, float cy,
			float dx, float dy, float z, int color, float u0, float v0, float u1, float v1, int light) {
		out.addVertex(ax, ay, z).setColor(color).setUv(u0, v0).setLight(light);
		out.addVertex(bx, by, z).setColor(color).setUv(u0, v1).setLight(light);
		out.addVertex(cx, cy, z).setColor(color).setUv(u1, v1).setLight(light);
		out.addVertex(dx, dy, z).setColor(color).setUv(u1, v0).setLight(light);
	}

	/**
	 * {@code BakedSheetGlyph.render}: kept as small as vanilla's so the JIT inlines the four
	 * vertex chains and scalarises their temporaries, as it does for vanilla's.
	 */
	private static void glyph(VertexConsumer out, Matrix4fc pose, float[] f, int o, float ox, float oy,
			float z, int color, int flags, int light) {
		float px = ox + f[o];
		float py = oy + f[o + 1];
		float up = f[o + 4];
		float down = f[o + 5];
		float x0 = px + f[o + 2];
		float x1 = px + f[o + 3];
		float y0 = py + up;
		float y1 = py + down;
		boolean italic = (flags & TextGeometry.F_ITALIC) != 0;
		float top = italic ? 1.0f - 0.25f * up : 0.0f;
		float bottom = italic ? 1.0f - 0.25f * down : 0.0f;
		float e = (flags & TextGeometry.F_EXTRA) != 0 ? 0.1f : 0.0f;
		float u0 = f[o + 6], v0 = f[o + 7], u1 = f[o + 8], v1 = f[o + 9];
		out.addVertex(pose, x0 + top - e, y0 - e, z).setColor(color).setUv(u0, v0).setLight(light);
		out.addVertex(pose, x0 + bottom - e, y1 + e, z).setColor(color).setUv(u0, v1).setLight(light);
		out.addVertex(pose, x1 + bottom + e, y1 + e, z).setColor(color).setUv(u1, v1).setLight(light);
		out.addVertex(pose, x1 + top + e, y0 - e, z).setColor(color).setUv(u1, v0).setLight(light);
	}

	/** {@code BakedSheetGlyph.buildEffect}. */
	private static void effect(VertexConsumer out, Matrix4fc pose, float[] f, int o, float ox, float oy,
			float z, int color, int light) {
		float off = f[o + 4];
		float x0 = ox + f[o] + off;
		float y0 = oy + f[o + 1] + off;
		float x1 = ox + f[o + 2] + off;
		float y1 = oy + f[o + 3] + off;
		float u0 = f[o + 6], v0 = f[o + 7], u1 = f[o + 8], v1 = f[o + 9];
		out.addVertex(pose, x0, y1, z).setColor(color).setUv(u0, v0).setLight(light);
		out.addVertex(pose, x1, y1, z).setColor(color).setUv(u0, v1).setLight(light);
		out.addVertex(pose, x1, y0, z).setColor(color).setUv(u1, v1).setLight(light);
		out.addVertex(pose, x0, y0, z).setColor(color).setUv(u1, v0).setLight(light);
	}

	/** The quads of one page of a string that spans several. */
	static final class Run implements TextRenderable {
		private final TextGeometry g;
		private final ParadoxTextAtlas.Page page;
		private final int from;
		private final int to;
		private final float ox;
		private final float oy;

		Run(TextGeometry g, ParadoxTextAtlas.Page page, int from, int to, float ox, float oy) {
			this.g = g;
			this.page = page;
			this.from = from;
			this.to = to;
			this.ox = ox;
			this.oy = oy;
		}

		@Override
		public void render(Matrix4fc pose, VertexConsumer out, int light, boolean flat) {
			renderQuads(g, from, to, ox, oy, pose, out, light, flat);
		}

		@Override
		public RenderType renderType(Font.DisplayMode mode) {
			return page.renderTypes.select(mode);
		}

		@Override
		public GpuTextureView textureView() {
			return page.view();
		}

		@Override
		public RenderPipeline guiPipeline() {
			return page.renderTypes.guiPipeline();
		}

		@Override
		public float left() {
			return ox + g.left;
		}

		@Override
		public float top() {
			return oy + g.top;
		}

		@Override
		public float right() {
			return ox + g.right;
		}

		@Override
		public float bottom() {
			return oy + g.bottom;
		}
	}
}
