package com.paradox.text;

import org.junit.jupiter.api.Test;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.TreeSet;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import java.util.stream.Stream;

import static org.junit.jupiter.api.Assertions.assertEquals;

/** {@code paradox-text.mixins.json} lists every mixin of the library, and nothing else. */
class MixinConfigTest {
	@Test
	void configListsEveryMixin() throws IOException {
		Path dir = Path.of("java/src/main/java/com/paradox/mixin/text");
		TreeSet<String> classes = new TreeSet<>();
		try (Stream<Path> files = Files.list(dir)) {
			files.map(p -> p.getFileName().toString())
					.filter(n -> n.endsWith(".java"))
					.forEach(n -> classes.add(n.substring(0, n.length() - 5)));
		}
		String json = Files.readString(Path.of("java/src/main/resources/paradox-text.mixins.json"));
		Matcher block = Pattern.compile("\"client\"\\s*:\\s*\\[([^]]*)]").matcher(json);
		block.find();
		TreeSet<String> listed = new TreeSet<>();
		Matcher name = Pattern.compile("\"([A-Za-z0-9_]+)\"").matcher(block.group(1));
		while (name.find()) {
			listed.add(name.group(1));
		}
		assertEquals(List.copyOf(classes), List.copyOf(listed));
	}
}
