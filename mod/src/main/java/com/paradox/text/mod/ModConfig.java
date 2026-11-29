package com.paradox.text.mod;

import java.io.IOException;
import java.io.Reader;
import java.io.Writer;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Properties;

/**
 * {@code config/paradox-text.properties}, written with its defaults on first launch.
 *
 * @param enabled {@code false} leaves every string to vanilla (same as {@code -Dparadox.text.vanilla=true})
 * @param stats   per-string timing for comparing with vanilla; costs a little, off by default
 */
record ModConfig(boolean enabled, boolean stats) {
	private static final String HEADER = """
			Paradox Text
			  enabled  false hands all text back to vanilla (restart to apply)
			  stats    true times every string against vanilla, for benchmarks only""";

	static ModConfig load(Path file) {
		Properties p = new Properties();
		p.setProperty("enabled", "true");
		p.setProperty("stats", "false");
		if (Files.isRegularFile(file)) {
			try (Reader r = Files.newBufferedReader(file)) {
				p.load(r);
			} catch (IOException | IllegalArgumentException e) {
				ParadoxTextMod.LOG.warn("paradox-text config unreadable, using defaults: {}", e.toString());
			}
		} else {
			try {
				Files.createDirectories(file.getParent());
				try (Writer w = Files.newBufferedWriter(file)) {
					p.store(w, HEADER);
				}
			} catch (IOException e) {
				ParadoxTextMod.LOG.debug("paradox-text config not written: {}", e.toString());
			}
		}
		return new ModConfig(
				!"false".equalsIgnoreCase(p.getProperty("enabled").trim()),
				"true".equalsIgnoreCase(p.getProperty("stats").trim()));
	}
}
