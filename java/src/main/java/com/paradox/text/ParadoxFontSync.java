package com.paradox.text;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import net.minecraft.resources.Identifier;
import net.minecraft.server.packs.resources.Resource;
import net.minecraft.server.packs.resources.ResourceManager;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.io.Reader;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;

/**
 * Mirrors the game's fonts into {@code paradox-text} after every font reload (start-up, F3+T, a
 * server pack, the Force Unicode and Japanese glyph options).
 *
 * <p>It follows {@code FontManager}'s rules: every {@code assets/<ns>/font/**.json} is a font;
 * its providers are the files of all packs, highest priority first and in file order inside a
 * file; a file whose JSON fails vanilla's codec is skipped as a whole, a provider whose asset
 * fails to load is skipped alone; {@code filter} is applied against the current options; a
 * {@code reference} inserts the referenced font's providers in place, and a font that references a
 * font no pack defines does not exist (vanilla falls back to its missing font set for it).
 *
 * <p>Referenced fonts are defined once and shared, so the default font's sheets and unifont are
 * decoded once however many pack fonts point at them.
 */
public final class ParadoxFontSync {
	private ParadoxFontSync() {
	}

	private static final class Walk {
		final ResourceManager rm;
		final long handle;
		final boolean uniform;
		final boolean jp;
		final Map<Identifier, List<Resource>> stacks;
		final Map<Identifier, Integer> done = new HashMap<>();
		final Set<Identifier> inProgress = new HashSet<>();
		final Set<Identifier> broken = new HashSet<>();
		int providers;

		Walk(ResourceManager rm, long handle, boolean uniform, boolean jp, Map<Identifier, List<Resource>> stacks) {
			this.rm = rm;
			this.handle = handle;
			this.uniform = uniform;
			this.jp = jp;
			this.stacks = stacks;
		}
	}

	public static void reload(ResourceManager rm, boolean uniform, boolean jp) {
		ParadoxTextEngine engine = ParadoxTextEngine.get();
		if (!engine.isAvailable()) {
			return;
		}
		long handle = engine.handle();
		if (handle == 0) {
			return;
		}
		long t0 = System.nanoTime();
		boolean ok = false;
		try {
			ParadoxTextNative.beginReload(handle);
			Map<Identifier, List<Resource>> files = rm.listResourceStacks("font", id -> id.getPath().endsWith(".json"));
			Map<Identifier, List<Resource>> stacks = new HashMap<>();
			for (Map.Entry<Identifier, List<Resource>> e : files.entrySet()) {
				String path = e.getKey().getPath();
				if (!path.startsWith("font/") || !path.endsWith(".json")) {
					continue;
				}
				String name = path.substring("font/".length(), path.length() - ".json".length());
				stacks.put(Identifier.fromNamespaceAndPath(e.getKey().getNamespace(), name), e.getValue());
			}
			Walk w = new Walk(rm, handle, uniform, jp, stacks);
			for (Identifier font : stacks.keySet()) {
				define(w, font);
			}
			ParadoxTextNative.endReload(handle);
			ok = true;
			int[] s = engine.nativeStats();
			ParadoxText.LOG.info("paradox-text: {} fonts, {} providers, {} glyphs in {} ms{}",
					w.done.size(), s[1], s[2], (System.nanoTime() - t0) / 1_000_000,
					w.broken.isEmpty() ? "" : " (unresolved: " + w.broken + ")");
		} catch (Throwable e) {
			ParadoxText.LOG.warn("paradox-text font sync failed, vanilla draws text: {}", e.toString());
		} finally {
			engine.onReload(ok);
		}
	}

	/** Defines {@code font} (after everything it references). Returns false if it cannot exist. */
	private static boolean define(Walk w, Identifier font) {
		if (w.done.containsKey(font)) {
			return !w.broken.contains(font);
		}
		List<Resource> resources = w.stacks.get(font);
		if (resources == null || !w.inProgress.add(font)) {
			return false;
		}
		// Parse every file first: references must be defined before this font's providers go in.
		List<List<JsonObject>> files = new ArrayList<>();
		for (int r = resources.size() - 1; r >= 0; r--) {
			List<JsonObject> providers = parseFile(resources.get(r), font);
			if (providers != null) {
				files.add(providers);
			}
		}
		boolean resolvable = true;
		for (List<JsonObject> file : files) {
			for (JsonObject p : file) {
				if ("reference".equals(type(p)) && matchesFilter(p, w)) {
					Identifier ref = Identifier.tryParse(p.get("id").getAsString());
					if (ref == null || !define(w, ref)) {
						resolvable = false;
					}
				}
			}
		}
		w.inProgress.remove(font);
		int id = ParadoxTextNative.defineFont(w.handle, font.toString().getBytes(StandardCharsets.UTF_8));
		w.done.put(font, id);
		if (!resolvable) {
			w.broken.add(font);
			return false;
		}
		for (List<JsonObject> file : files) {
			for (JsonObject p : file) {
				if (matchesFilter(p, w)) {
					register(w, id, p);
				}
			}
		}
		return true;
	}

	private static String type(JsonObject p) {
		JsonElement t = p.get("type");
		if (t == null || !t.isJsonPrimitive()) {
			return "";
		}
		// Vanilla's codec takes the bare names only ("bitmap", not "minecraft:bitmap").
		return t.getAsString();
	}

	/** The providers of one file, or {@code null} if vanilla's codec would reject the file. */
	private static List<JsonObject> parseFile(Resource res, Identifier font) {
		try (Reader reader = res.openAsReader()) {
			JsonElement root = JsonParser.parseReader(reader);
			if (!root.isJsonObject() || !root.getAsJsonObject().has("providers")
					|| !root.getAsJsonObject().get("providers").isJsonArray()) {
				return null;
			}
			List<JsonObject> out = new ArrayList<>();
			for (JsonElement e : root.getAsJsonObject().getAsJsonArray("providers")) {
				if (!e.isJsonObject() || !valid(e.getAsJsonObject())) {
					ParadoxText.LOG.debug("font {} in {} rejected like vanilla: bad provider {}",
							font, res.sourcePackId(), e);
					return null;
				}
				out.add(e.getAsJsonObject());
			}
			return out;
		} catch (Exception e) {
			ParadoxText.LOG.debug("font {} in {} unreadable: {}", font, res.sourcePackId(), e.toString());
			return null;
		}
	}

	private static boolean isCodepoint(String s) {
		return s != null && s.codePointCount(0, s.length()) == 1;
	}

	private static boolean isId(JsonObject p, String field) {
		JsonElement e = p.get(field);
		return e != null && e.isJsonPrimitive() && Identifier.tryParse(e.getAsString()) != null;
	}

	/** The checks vanilla's provider codecs make. */
	private static boolean valid(JsonObject p) {
		if (p.has("filter")) {
			if (!p.get("filter").isJsonObject()) {
				return false;
			}
			for (Map.Entry<String, JsonElement> f : p.getAsJsonObject("filter").entrySet()) {
				if (!f.getKey().equals("uniform") && !f.getKey().equals("jp")) {
					return false;
				}
				if (!f.getValue().isJsonPrimitive() || !f.getValue().getAsJsonPrimitive().isBoolean()) {
					return false;
				}
			}
		}
		try {
			switch (type(p)) {
				case "bitmap" -> {
					if (!isId(p, "file") || !p.has("ascent") || !p.has("chars") || !p.get("chars").isJsonArray()) {
						return false;
					}
					int height = p.has("height") ? p.get("height").getAsNumber().intValue() : 8;
					int ascent = p.get("ascent").getAsNumber().intValue();
					if (ascent > height) {
						return false;
					}
					JsonArray rows = p.getAsJsonArray("chars");
					if (rows.isEmpty()) {
						return false;
					}
					int width = -1;
					for (JsonElement row : rows) {
						int n = row.getAsString().codePointCount(0, row.getAsString().length());
						if (n == 0 || (width >= 0 && n != width)) {
							return false;
						}
						width = n;
					}
					return true;
				}
				case "space" -> {
					if (!p.has("advances") || !p.get("advances").isJsonObject()) {
						return false;
					}
					for (Map.Entry<String, JsonElement> e : p.getAsJsonObject("advances").entrySet()) {
						if (!isCodepoint(e.getKey())) {
							return false;
						}
						e.getValue().getAsFloat();
					}
					return true;
				}
				case "ttf" -> {
					return isId(p, "file");
				}
				case "unihex" -> {
					if (!isId(p, "hex_file")) {
						return false;
					}
					if (p.has("size_overrides")) {
						for (JsonElement o : p.getAsJsonArray("size_overrides")) {
							JsonObject r = o.getAsJsonObject();
							if (!isCodepoint(r.get("from").getAsString()) || !isCodepoint(r.get("to").getAsString())) {
								return false;
							}
							r.get("left").getAsInt();
							r.get("right").getAsInt();
						}
					}
					return true;
				}
				case "reference" -> {
					return isId(p, "id");
				}
				default -> {
					return false;
				}
			}
		} catch (RuntimeException e) {
			return false;
		}
	}

	private static boolean matchesFilter(JsonObject p, Walk w) {
		if (!p.has("filter")) {
			return true;
		}
		JsonObject f = p.getAsJsonObject("filter");
		if (f.has("uniform") && f.get("uniform").getAsBoolean() != w.uniform) {
			return false;
		}
		return !f.has("jp") || f.get("jp").getAsBoolean() == w.jp;
	}

	private static void register(Walk w, int font, JsonObject p) {
		try {
			switch (type(p)) {
				case "space" -> registerSpace(w, font, p);
				case "bitmap" -> registerBitmap(w, font, p);
				case "ttf" -> registerTtf(w, font, p);
				case "unihex" -> registerUnihex(w, font, p);
				case "reference" -> {
					Identifier ref = Identifier.tryParse(p.get("id").getAsString());
					Integer other = ref != null ? w.done.get(ref) : null;
					if (other != null) {
						ParadoxTextNative.appendFont(w.handle, font, other);
					}
				}
				default -> {
				}
			}
		} catch (Exception e) {
			ParadoxText.LOG.debug("font provider skipped like vanilla: {} ({})", p, e.toString());
		}
	}

	private static void registerSpace(Walk w, int font, JsonObject p) {
		JsonObject advances = p.getAsJsonObject("advances");
		int[] cps = new int[advances.size()];
		float[] widths = new float[advances.size()];
		int i = 0;
		for (Map.Entry<String, JsonElement> e : advances.entrySet()) {
			cps[i] = e.getKey().codePointAt(0);
			widths[i] = e.getValue().getAsFloat();
			i++;
		}
		ParadoxTextNative.addSpace(w.handle, font, cps, widths);
		w.providers++;
	}

	private static byte[] read(Walk w, Identifier loc) throws java.io.IOException {
		Optional<Resource> res = w.rm.getResource(loc);
		if (res.isEmpty()) {
			return null;
		}
		try (InputStream in = res.get().open()) {
			return in.readAllBytes();
		}
	}

	private static void registerBitmap(Walk w, int font, JsonObject p) throws java.io.IOException {
		Identifier file = Identifier.parse(p.get("file").getAsString()).withPrefix("textures/");
		byte[] png = read(w, file);
		if (png == null) {
			return;
		}
		JsonArray rows = p.getAsJsonArray("chars");
		int cols = rows.get(0).getAsString().codePointCount(0, rows.get(0).getAsString().length());
		int[] grid = new int[cols * rows.size()];
		int i = 0;
		for (JsonElement row : rows) {
			for (int cp : row.getAsString().codePoints().toArray()) {
				grid[i++] = cp;
			}
		}
		int height = p.has("height") ? p.get("height").getAsNumber().intValue() : 8;
		int ascent = p.get("ascent").getAsNumber().intValue();
		count(w, ParadoxTextNative.addBitmap(w.handle, font, png, grid, cols, height, ascent));
	}

	private static void registerTtf(Walk w, int font, JsonObject p) throws java.io.IOException {
		Identifier file = Identifier.parse(p.get("file").getAsString()).withPrefix("font/");
		byte[] ttf = read(w, file);
		if (ttf == null) {
			return;
		}
		StringBuilder skip = new StringBuilder();
		if (p.has("skip")) {
			JsonElement sk = p.get("skip");
			if (sk.isJsonArray()) {
				for (JsonElement e : sk.getAsJsonArray()) {
					skip.append(e.getAsString());
				}
			} else {
				skip.append(sk.getAsString());
			}
		}
		count(w, ParadoxTextNative.addTtf(w.handle, font, ttf, skip.codePoints().toArray()));
	}

	private static void registerUnihex(Walk w, int font, JsonObject p) throws java.io.IOException {
		byte[] raw = read(w, Identifier.parse(p.get("hex_file").getAsString()));
		if (raw == null) {
			return;
		}
		byte[] hex = raw;
		if (raw.length >= 4 && raw[0] == 'P' && raw[1] == 'K') {
			ByteArrayOutputStream all = new ByteArrayOutputStream(Math.max(1 << 16, raw.length * 3));
			try (ZipInputStream zip = new ZipInputStream(new ByteArrayInputStream(raw))) {
				ZipEntry entry;
				while ((entry = zip.getNextEntry()) != null) {
					if (!entry.isDirectory() && entry.getName().endsWith(".hex")) {
						zip.transferTo(all);
						all.write('\n');
					}
				}
			}
			hex = all.toByteArray();
		}
		List<Integer> ov = new ArrayList<>();
		if (p.has("size_overrides")) {
			for (JsonElement e : p.getAsJsonArray("size_overrides")) {
				JsonObject o = e.getAsJsonObject();
				ov.add(o.get("from").getAsString().codePointAt(0));
				ov.add(o.get("to").getAsString().codePointAt(0));
				ov.add(o.get("left").getAsInt());
				ov.add(o.get("right").getAsInt());
			}
		}
		int[] overrides = ov.stream().mapToInt(Integer::intValue).toArray();
		count(w, ParadoxTextNative.addUnihex(w.handle, font, hex, overrides));
	}

	/** Counts an accepted provider; a rejected one is logged with the native side's reason. */
	private static void count(Walk w, int result) {
		if (result >= 0) {
			w.providers++;
			return;
		}
		byte[] why = ParadoxTextNative.lastError();
		if (why != null) {
			ParadoxText.LOG.debug("font provider rejected like vanilla: {}", new String(why, java.nio.charset.StandardCharsets.UTF_8));
		}
	}
}
