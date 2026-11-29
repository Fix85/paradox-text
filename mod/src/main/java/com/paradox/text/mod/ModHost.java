package com.paradox.text.mod;

import com.mojang.blaze3d.platform.NativeImage;
import com.mojang.blaze3d.systems.RenderSystem;
import com.mojang.blaze3d.textures.GpuTexture;
import com.paradox.text.ParadoxText;
import com.paradox.text.ParadoxTextHost;
import org.lwjgl.system.MemoryUtil;

import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.HexFormat;
import java.util.Locale;

/**
 * The standalone host: loads {@code libparadox_text} bundled in the jar and writes atlas pages the
 * way Minecraft 26.2 does.
 *
 * <p>The library is copied to {@code .paradox-text/natives/<sha256>/} under the game directory and
 * loaded from there: a path named after its content never needs overwriting, so an old game still
 * running elsewhere keeps its copy. {@code -Dparadox.text.native=<file>} loads a given library
 * instead (development, unsupported platforms).
 */
final class ModHost implements ParadoxTextHost {
	private final Path gameDir;

	ModHost(Path gameDir) {
		this.gameDir = gameDir;
	}

	@Override
	public boolean loadNatives() {
		String override = System.getProperty("paradox.text.native");
		if (override != null && !override.isBlank()) {
			System.load(Path.of(override).toAbsolutePath().toString());
			ParadoxTextMod.LOG.info("paradox-text {}: native library {}", ParadoxText.VERSION, override);
			return true;
		}
		String platform = platform();
		String resource = "/natives/" + platform + "/" + System.mapLibraryName("paradox_text");
		try (InputStream in = ModHost.class.getResourceAsStream(resource)) {
			if (in == null) {
				ParadoxTextMod.LOG.warn("paradox-text has no native library for {}, vanilla draws text", platform);
				return false;
			}
			byte[] bytes = in.readAllBytes();
			Path dir = gameDir.resolve(".paradox-text").resolve("natives").resolve(sha256(bytes).substring(0, 16));
			Path file = dir.resolve(System.mapLibraryName("paradox_text"));
			if (!Files.isRegularFile(file) || Files.size(file) != bytes.length) {
				Files.createDirectories(dir);
				Path tmp = Files.createTempFile(dir, "lib", ".tmp");
				Files.write(tmp, bytes);
				Files.move(tmp, file, StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
			}
			System.load(file.toAbsolutePath().toString());
			ParadoxTextMod.LOG.info("paradox-text {} on {}", ParadoxText.VERSION, platform);
			return true;
		} catch (IOException | UnsatisfiedLinkError e) {
			ParadoxTextMod.LOG.warn("paradox-text native library failed to load, vanilla draws text: {}", e.toString());
			return false;
		}
	}

	/** {@code linux-x86_64}, {@code windows-aarch64}, {@code macos-aarch64} and so on. */
	static String platform() {
		String os = System.getProperty("os.name", "").toLowerCase(Locale.ROOT);
		String arch = System.getProperty("os.arch", "").toLowerCase(Locale.ROOT);
		String o = os.contains("win") ? "windows" : os.contains("mac") || os.contains("darwin") ? "macos" : "linux";
		String a = switch (arch) {
			case "amd64", "x86_64" -> "x86_64";
			case "aarch64", "arm64" -> "aarch64";
			default -> arch;
		};
		return o + "-" + a;
	}

	private static String sha256(byte[] bytes) {
		try {
			return HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(bytes));
		} catch (NoSuchAlgorithmException e) {
			throw new IllegalStateException(e);
		}
	}

	@Override
	public void upload(GpuTexture texture, NativeImage pixels, int x, int y, int w, int h) {
		if (w <= 0 || h <= 0) {
			return;
		}
		int imgW = pixels.getWidth();
		if (x == 0 && w == imgW) {
			// Whole rows are contiguous in the image: upload them in place.
			ByteBuffer rows = MemoryUtil.memByteBuffer(pixels.getPointer() + (long) y * imgW * 4L, h * imgW * 4);
			RenderSystem.getDevice().createCommandEncoder().writeToTexture(texture, rows, 0, 0, 0, y, imgW, h);
			return;
		}
		ByteBuffer tmp = MemoryUtil.memAlloc(w * h * 4);
		try {
			long src = pixels.getPointer();
			long dst = MemoryUtil.memAddress(tmp);
			long row = (long) w * 4L;
			for (int r = 0; r < h; r++) {
				MemoryUtil.memCopy(src + ((long) (y + r) * imgW + x) * 4L, dst + r * row, row);
			}
			RenderSystem.getDevice().createCommandEncoder().writeToTexture(texture, tmp, 0, 0, x, y, w, h);
		} finally {
			MemoryUtil.memFree(tmp);
		}
	}
}
