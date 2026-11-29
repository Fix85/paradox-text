package com.paradox.text.mod;

import com.paradox.text.ParadoxText;
import net.fabricmc.api.ClientModInitializer;
import net.fabricmc.loader.api.FabricLoader;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/** The Fabric entry point: reads the config and installs {@link ModHost}. */
public final class ParadoxTextMod implements ClientModInitializer {
	public static final Logger LOG = LoggerFactory.getLogger("paradox-text");

	@Override
	public void onInitializeClient() {
		ModConfig config = ModConfig.load(FabricLoader.getInstance().getConfigDir().resolve("paradox-text.properties"));
		if (!config.enabled()) {
			// Read once by ParadoxTextEngine; set before it is first touched.
			System.setProperty("paradox.text.vanilla", "true");
		}
		if (config.stats()) {
			System.setProperty("paradox.text.stats", "true");
		}
		ParadoxText.install(new ModHost(FabricLoader.getInstance().getGameDir()));
	}
}
