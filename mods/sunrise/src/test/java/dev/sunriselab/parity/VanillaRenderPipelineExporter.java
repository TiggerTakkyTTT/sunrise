package dev.sunriselab.parity;

import com.google.gson.Gson;
import com.mojang.blaze3d.pipeline.RenderPipeline;
import java.lang.reflect.Field;
import java.lang.reflect.Modifier;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import java.util.TreeSet;
import net.minecraft.client.renderer.pipeline.RenderPipelines;

/** Read Minecraft 26.4's built-in pipeline locations without maintaining a copy of their keys. */
public final class VanillaRenderPipelineExporter {
    private static List<String> locations() throws ReflectiveOperationException {
        var locations = new TreeSet<String>();
        for (Field field : RenderPipelines.class.getDeclaredFields()) {
            if (Modifier.isStatic(field.getModifiers()) && field.getType() == RenderPipeline.class) {
                if (!field.trySetAccessible()) {
                    throw new IllegalAccessException("Cannot read built-in pipeline " + field.getName());
                }
                RenderPipeline pipeline = (RenderPipeline) field.get(null);
                if (pipeline.getLocation() == null) {
                    throw new IllegalStateException("Built-in pipeline has no location: " + field.getName());
                }
                locations.add(pipeline.getLocation().toString());
            }
        }
        if (locations.isEmpty()) {
            throw new IllegalStateException("Minecraft 26.4 has no built-in render pipeline locations");
        }
        return List.copyOf(locations);
    }

    public static void main(String[] args) throws Exception {
        Files.writeString(Path.of(args[0]), new Gson().toJson(Map.of("all", locations())));
    }
}
