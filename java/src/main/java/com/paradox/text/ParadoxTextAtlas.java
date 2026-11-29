package com.paradox.text;

import com.mojang.blaze3d.platform.NativeImage;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.font.GlyphRenderTypes;
import net.minecraft.client.renderer.texture.DynamicTexture;
import net.minecraft.resources.Identifier;
import org.lwjgl.system.MemoryUtil;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.List;

/**
 * GPU pages for {@code paradox-text} glyphs: RGBA textures of {@value #SIDE} squared, registered in
 * the {@link net.minecraft.client.renderer.texture.TextureManager} like vanilla's font textures.
 *
 * <p>Each page carries vanilla's own {@link GlyphRenderTypes#createForColorTexture} render types, so
 * GUI text draws through {@code RenderPipelines.GUI_TEXT} with the NEAREST sampler and world text
 * (name tags, signs, text displays) through the same text render types vanilla's glyphs use.
 *
 * <p>Glyph pixels arrive from {@link ParadoxTextNative#takeUploads} as small patches; they are
 * copied into the page's CPU image and each page uploads the union of its patches once.
 */
public final class ParadoxTextAtlas implements AutoCloseable {
	public static final int SIDE = 1024;

	private static final int MAX_PATCHES = 256;
	private static final int HEADER_BYTES = MAX_PATCHES * 12;

	private final List<Page> pages = new ArrayList<>();
	private ByteBuffer header;
	private ByteBuffer pixels;

	/** Copies every queued glyph into its page and uploads the touched rectangles. */
	public void sync(long handle) {
		if (handle == 0) {
			return;
		}
		if (header == null) {
			header = MemoryUtil.memAlloc(HEADER_BYTES).order(ByteOrder.LITTLE_ENDIAN);
			pixels = MemoryUtil.memAlloc(512 * 1024).order(ByteOrder.LITTLE_ENDIAN);
		}
		boolean any = false;
		for (int guard = 0; guard < 4096; guard++) {
			header.clear();
			pixels.clear();
			int count = ParadoxTextNative.takeUploads(handle, header, pixels);
			if (count == 0) {
				break;
			}
			if (count < 0) {
				int needed = -count;
				MemoryUtil.memFree(pixels);
				pixels = MemoryUtil.memAlloc(Math.max(needed, pixels.capacity() * 2)).order(ByteOrder.LITTLE_ENDIAN);
				continue;
			}
			long src = MemoryUtil.memAddress(pixels);
			for (int i = 0; i < count; i++) {
				int base = i * 12;
				int page = header.getShort(base) & 0xFFFF;
				int x = header.getShort(base + 2) & 0xFFFF;
				int y = header.getShort(base + 4) & 0xFFFF;
				int w = header.getShort(base + 6) & 0xFFFF;
				int h = header.getShort(base + 8) & 0xFFFF;
				page(page).copy(x, y, w, h, src);
				src += (long) w * h * 4L;
			}
			any = true;
		}
		if (any) {
			for (Page p : pages) {
				p.flush();
			}
		}
	}

	/** Page {@code index}, created on first use. */
	public Page page(int index) {
		while (pages.size() <= index) {
			pages.add(new Page(pages.size()));
		}
		return pages.get(index);
	}

	public int pageCount() {
		return pages.size();
	}

	@Override
	public void close() {
		for (Page p : pages) {
			p.close();
		}
		pages.clear();
		if (header != null) {
			MemoryUtil.memFree(header);
			MemoryUtil.memFree(pixels);
			header = null;
			pixels = null;
		}
	}

	/** One RGBA page. */
	public static final class Page implements AutoCloseable {
		final Identifier id;
		final GlyphRenderTypes renderTypes;
		private final NativeImage image;
		private final DynamicTexture texture;
		private int dirtyX0 = Integer.MAX_VALUE, dirtyY0 = Integer.MAX_VALUE, dirtyX1, dirtyY1;

		Page(int index) {
			this.id = Identifier.fromNamespaceAndPath("paradox", "text/page_" + index);
			this.image = new NativeImage(SIDE, SIDE, true);
			String label = "paradox_text_page_" + index;
			this.texture = new DynamicTexture(() -> label, image);
			Minecraft.getInstance().getTextureManager().register(id, texture);
			this.renderTypes = GlyphRenderTypes.createForColorTexture(id);
			ParadoxText.LOG.debug("paradox-text atlas page {} created", index);
		}

		public com.mojang.blaze3d.textures.GpuTextureView view() {
			return texture.getTextureView();
		}

		void copy(int x, int y, int w, int h, long src) {
			if (w <= 0 || h <= 0 || x + w > SIDE || y + h > SIDE) {
				return;
			}
			long dst = image.getPointer();
			long row = (long) w * 4L;
			for (int r = 0; r < h; r++) {
				MemoryUtil.memCopy(src + r * row, dst + ((long) (y + r) * SIDE + x) * 4L, row);
			}
			dirtyX0 = Math.min(dirtyX0, x);
			dirtyY0 = Math.min(dirtyY0, y);
			dirtyX1 = Math.max(dirtyX1, x + w);
			dirtyY1 = Math.max(dirtyY1, y + h);
		}

		void flush() {
			if (dirtyX0 >= dirtyX1 || dirtyY0 >= dirtyY1) {
				return;
			}
			ParadoxTextHost host = ParadoxText.host();
			if (host != null) {
				host.upload(texture.getTexture(), image, dirtyX0, dirtyY0, dirtyX1 - dirtyX0, dirtyY1 - dirtyY0);
			}
			dirtyX0 = dirtyY0 = Integer.MAX_VALUE;
			dirtyX1 = dirtyY1 = 0;
		}

		@Override
		public void close() {
			Minecraft.getInstance().getTextureManager().release(id);
		}
	}
}
