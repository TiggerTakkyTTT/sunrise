package dev.sunriselab.parity;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.world.level.block.sounds.BlockSoundSet;

/** Reads 26.4's data driven block sound sets from the verified vanilla resources. */
final class VanillaBlockSoundSets {
    private VanillaBlockSoundSets() {}

    static JsonObject read(Path resourceRoot, ResourceKey<BlockSoundSet> key) throws IOException {
        Identifier id = key.identifier();
        Path file = resourceRoot.resolve("data")
                .resolve(id.getNamespace())
                .resolve("block_sound_set")
                .resolve(id.getPath() + ".json");
        try (var reader = Files.newBufferedReader(file)) {
            return JsonParser.parseReader(reader).getAsJsonObject();
        }
    }

    static float number(JsonObject soundSet, String key, float defaultValue) {
        JsonElement value = soundSet.get(key);
        return value == null ? defaultValue : value.getAsFloat();
    }

    static String sound(JsonObject soundSet, String key) {
        JsonElement value = soundSet.get(key + "_sound");
        if (value == null) return null;
        if (value.isJsonPrimitive() && value.getAsJsonPrimitive().isString()) return value.getAsString();
        if (value.isJsonObject()) {
            JsonElement id = value.getAsJsonObject().get("sound_id");
            if (id != null && id.isJsonPrimitive() && id.getAsJsonPrimitive().isString()) return id.getAsString();
        }
        throw new IllegalArgumentException("Invalid block sound reference for " + key + ": " + value);
    }
}
