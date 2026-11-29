package com.paradox.text;

import org.jspecify.annotations.Nullable;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Entry point for hosts: {@link #install} a {@link ParadoxTextHost} and register the mixins of
 * {@code paradox-text.mixins.json}; from then on {@code Font.prepareText} goes through
 * {@link ParadoxTextEngine}.
 */
public final class ParadoxText {
	/** Version of these classes; the native side must report the same major and minor. */
	public static final String VERSION = "0.3.0";

	static final Logger LOG = LoggerFactory.getLogger("paradox-text");

	private static volatile @Nullable ParadoxTextHost host;

	private ParadoxText() {
	}

	/** Sets the host. Call it once, early (a mod initializer), before any text is drawn. */
	public static void install(ParadoxTextHost host) {
		if (ParadoxText.host != null && ParadoxText.host != host) {
			LOG.warn("paradox-text host replaced: {} -> {}", ParadoxText.host.getClass().getName(), host.getClass().getName());
		}
		ParadoxText.host = host;
	}

	static @Nullable ParadoxTextHost host() {
		return host;
	}

	/** Whether paradox-text is drawing text right now (natives loaded, fonts mirrored, not bypassed). */
	public static boolean active() {
		return ParadoxTextEngine.get().active();
	}

	/** Major and minor of {@link #VERSION} packed like {@code nativeVersion()}, patch dropped. */
	static int expectedNative() {
		String[] p = VERSION.split("\\.");
		return Integer.parseInt(p[0]) << 16 | Integer.parseInt(p[1]) << 8;
	}
}
