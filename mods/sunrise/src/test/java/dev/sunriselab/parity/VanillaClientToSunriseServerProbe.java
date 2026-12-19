package dev.sunriselab.parity;

import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.EOFException;
import java.io.IOException;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.zip.Deflater;
import java.util.zip.Inflater;
import net.minecraft.SharedConstants;
import net.minecraft.core.LayeredRegistryAccess;
import net.minecraft.core.Registry;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.RegistrySynchronization;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.VarInt;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.common.ClientboundKeepAlivePacket;
import net.minecraft.network.protocol.common.ClientboundUpdateTagsPacket;
import net.minecraft.network.protocol.common.ServerboundClientInformationPacket;
import net.minecraft.network.protocol.common.ServerboundKeepAlivePacket;
import net.minecraft.tags.TagNetworkSerialization;
import net.minecraft.network.protocol.configuration.ClientConfigurationPacketListener;
import net.minecraft.network.protocol.configuration.ClientboundFinishConfigurationPacket;
import net.minecraft.network.protocol.configuration.ClientboundRegistryDataPacket;
import net.minecraft.network.protocol.configuration.ClientboundSelectKnownPacks;
import net.minecraft.network.protocol.configuration.ConfigurationProtocols;
import net.minecraft.network.protocol.configuration.ServerboundFinishConfigurationPacket;
import net.minecraft.network.protocol.configuration.ServerboundSelectKnownPacks;
import net.minecraft.network.protocol.game.ClientGamePacketListener;
import net.minecraft.network.protocol.game.ClientboundLevelChunkWithLightPacket;
import net.minecraft.network.protocol.game.ClientboundLoginPacket;
import net.minecraft.network.protocol.game.ClientboundPlayerPositionPacket;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.PalettedContainerFactory;
import net.minecraft.network.protocol.game.ServerboundAcceptTeleportationPacket;
import net.minecraft.network.protocol.game.ServerboundMovePlayerPacket;
import net.minecraft.network.protocol.handshake.ClientIntent;
import net.minecraft.network.protocol.handshake.ClientIntentionPacket;
import net.minecraft.network.protocol.handshake.HandshakeProtocols;
import net.minecraft.network.protocol.login.ClientLoginPacketListener;
import net.minecraft.network.protocol.login.ClientboundLoginFinishedPacket;
import net.minecraft.network.protocol.login.ClientboundSetupCompressionPacket;
import net.minecraft.network.protocol.login.ConnectionOptionsPacket;
import net.minecraft.network.protocol.login.LoginProtocols;
import net.minecraft.network.protocol.login.ServerboundHelloPacket;
import net.minecraft.network.protocol.login.ServerboundLoginAcknowledgedPacket;
import net.minecraft.resources.RegistryDataLoader;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ClientInformation;
import net.minecraft.server.packs.resources.ResourceProvider;

/**
 * Authoritative Vanilla 26.4 RC1 client-codec probe against a live Sunrise server.
 *
 * Uses Vanilla 26.4 RC1's own HandshakeProtocols, LoginProtocols, ConfigurationProtocols,
 * and GameProtocols codecs over real TCP with Zlib compression to verify Sunrise server
 * wire compatibility across Login, Configuration, and Play.
 */
public final class VanillaClientToSunriseServerProbe {
    private final DataInputStream in;
    private final DataOutputStream out;
    private int compressionThreshold = -1;

    private VanillaClientToSunriseServerProbe(Socket socket) throws IOException {
        this.in = new DataInputStream(socket.getInputStream());
        this.out = new DataOutputStream(socket.getOutputStream());
    }

    private static int readVarInt(DataInputStream in) throws IOException {
        int result = 0;
        int shift = 0;
        while (true) {
            int b = in.read();
            if (b < 0) {
                throw new EOFException("EOF reading VarInt");
            }
            result |= (b & 0x7F) << shift;
            if ((b & 0x80) == 0) {
                return result;
            }
            shift += 7;
            if (shift >= 35) {
                throw new IOException("VarInt too big");
            }
        }
    }

    private static void writeVarInt(ByteArrayOutputStream out, int value) {
        int v = value;
        while (true) {
            if ((v & ~0x7F) == 0) {
                out.write(v);
                return;
            }
            out.write((v & 0x7F) | 0x80);
            v >>>= 7;
        }
    }

    private byte[] readRawPacket() throws IOException {
        int frameLen = readVarInt(in);
        byte[] frame = new byte[frameLen];
        in.readFully(frame);
        if (compressionThreshold < 0) {
            return frame;
        }
        ByteBuf buf = Unpooled.wrappedBuffer(frame);
        int uncompressedLen = VarInt.read(buf);
        byte[] rest = new byte[buf.readableBytes()];
        buf.readBytes(rest);
        if (uncompressedLen == 0) {
            return rest;
        }
        Inflater inflater = new Inflater();
        inflater.setInput(rest);
        byte[] outBytes = new byte[uncompressedLen];
        try {
            int n = inflater.inflate(outBytes);
            if (n != uncompressedLen) {
                throw new IOException("Inflate length mismatch: got " + n + " want " + uncompressedLen);
            }
            return outBytes;
        } catch (Exception e) {
            throw new IOException("Inflate failed", e);
        } finally {
            inflater.end();
        }
    }

    private void sendRawPacket(byte[] payload) throws IOException {
        ByteArrayOutputStream frame = new ByteArrayOutputStream();
        if (compressionThreshold < 0) {
            writeVarInt(frame, payload.length);
            frame.write(payload);
        } else if (payload.length < compressionThreshold) {
            ByteArrayOutputStream inner = new ByteArrayOutputStream();
            writeVarInt(inner, 0);
            inner.write(payload);
            byte[] bytes = inner.toByteArray();
            writeVarInt(frame, bytes.length);
            frame.write(bytes);
        } else {
            Deflater deflater = new Deflater();
            deflater.setInput(payload);
            deflater.finish();
            ByteArrayOutputStream compressed = new ByteArrayOutputStream();
            byte[] tmp = new byte[4096];
            while (!deflater.finished()) {
                int n = deflater.deflate(tmp);
                compressed.write(tmp, 0, n);
            }
            deflater.end();
            ByteArrayOutputStream inner = new ByteArrayOutputStream();
            writeVarInt(inner, payload.length);
            inner.write(compressed.toByteArray());
            byte[] bytes = inner.toByteArray();
            writeVarInt(frame, bytes.length);
            frame.write(bytes);
        }
        out.write(frame.toByteArray());
        out.flush();
    }

    private <L extends net.minecraft.network.PacketListener> void sendPacket(
        ProtocolInfo<L> protocol,
        Packet<? super L> packet
    ) throws IOException {
        ByteBuf buf = Unpooled.buffer();
        protocol.codec().encode(buf, packet);
        byte[] bytes = new byte[buf.readableBytes()];
        buf.readBytes(bytes);
        buf.release();
        sendRawPacket(bytes);
    }

    private <L extends net.minecraft.network.PacketListener> Packet<? super L> recvPacket(
        ProtocolInfo<L> protocol
    ) throws IOException {
        byte[] raw = readRawPacket();
        ByteBuf buf = Unpooled.wrappedBuffer(raw);
        Packet<? super L> packet = protocol.codec().decode(buf);
        if (buf.readableBytes() != 0) {
            throw new IOException(
                "Trailing bytes (" + buf.readableBytes() + ") decoding " + packet.getClass().getSimpleName()
            );
        }
        buf.release();
        return packet;
    }

    @SuppressWarnings("unchecked")
    private static <T> Registry.PendingTags<T> resolveRegistryTags(
        RegistryAccess.Frozen context,
        ResourceKey<? extends Registry<?>> registryKey,
        TagNetworkSerialization.NetworkPayload tags
    ) {
        Registry<T> staticRegistry = (Registry<T>) context.lookupOrThrow(registryKey);
        return staticRegistry.prepareTagReload(tags.resolve(staticRegistry));
    }

    public static void main(String[] args) throws Exception {
        if (args.length < 2) {
            System.err.println("Usage: VanillaClientToSunriseServerProbe <host> <port> [name]");
            System.exit(2);
        }
        String host = args[0];
        int port = Integer.parseInt(args[1]);
        String name = args.length >= 3 ? args[2] : "VanillaProbe";

        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();

        UUID uuid = UUID.nameUUIDFromBytes(("OfflinePlayer:" + name).getBytes(StandardCharsets.UTF_8));
        Map<String, Integer> loginCounts = new LinkedHashMap<>();
        Map<String, Integer> configCounts = new LinkedHashMap<>();
        Map<String, Integer> playCounts = new LinkedHashMap<>();

        try (Socket socket = new Socket(host, port)) {
            socket.setSoTimeout(15000);
            VanillaClientToSunriseServerProbe client = new VanillaClientToSunriseServerProbe(socket);

            // 1. Handshake (protocol 778, LOGIN)
            client.sendPacket(
                HandshakeProtocols.SERVERBOUND,
                new ClientIntentionPacket(SharedConstants.getProtocolVersion(), host, port, ClientIntent.LOGIN)
            );
            // 2. Login Hello
            client.sendPacket(LoginProtocols.SERVERBOUND, new ServerboundHelloPacket(name, uuid));

            int stagedThreshold = -1;
            int loginOptions = -1;
            while (true) {
                Packet<? super ClientLoginPacketListener> pkt = client.recvPacket(LoginProtocols.CLIENTBOUND);
                String cls = pkt.getClass().getSimpleName();
                loginCounts.merge(cls, 1, Integer::sum);
                if (pkt instanceof ClientboundSetupCompressionPacket comp) {
                    stagedThreshold = comp.compressionThreshold();
                } else if (pkt instanceof ClientboundLoginFinishedPacket fin) {
                    loginOptions = fin.options();
                    client.sendPacket(LoginProtocols.SERVERBOUND, ServerboundLoginAcknowledgedPacket.INSTANCE);
                    if (ConnectionOptionsPacket.isCompression((byte) loginOptions) && stagedThreshold >= 0) {
                        client.compressionThreshold = stagedThreshold;
                    }
                    break;
                }
            }

            // 3. Configuration
            client.sendPacket(
                ConfigurationProtocols.SERVERBOUND,
                new ServerboundClientInformationPacket(ClientInformation.createDefault())
            );
            Map<ResourceKey<? extends Registry<?>>, List<RegistrySynchronization.PackedRegistryEntry>> regEntries = new HashMap<>();
            Map<ResourceKey<? extends Registry<?>>, TagNetworkSerialization.NetworkPayload> regTags = new HashMap<>();
            while (true) {
                Packet<? super ClientConfigurationPacketListener> pkt = client.recvPacket(ConfigurationProtocols.CLIENTBOUND);
                String cls = pkt.getClass().getSimpleName();
                configCounts.merge(cls, 1, Integer::sum);
                if (pkt instanceof ClientboundSelectKnownPacks packs) {
                    client.sendPacket(
                        ConfigurationProtocols.SERVERBOUND,
                        new ServerboundSelectKnownPacks(List.of())
                    );
                } else if (pkt instanceof ClientboundRegistryDataPacket reg) {
                    regEntries.put(reg.registry(), reg.entries());
                } else if (pkt instanceof ClientboundUpdateTagsPacket tagsPkt) {
                    regTags.putAll(tagsPkt.tags());
                } else if (pkt instanceof ClientboundKeepAlivePacket ka) {
                    client.sendPacket(ConfigurationProtocols.SERVERBOUND, new ServerboundKeepAlivePacket(ka.getId()));
                } else if (pkt instanceof ClientboundFinishConfigurationPacket) {
                    client.sendPacket(ConfigurationProtocols.SERVERBOUND, ServerboundFinishConfigurationPacket.INSTANCE);
                    break;
                }
            }

            Map<ResourceKey<? extends Registry<?>>, RegistryDataLoader.NetworkedRegistryData> rawRegistries = new HashMap<>();
            for (var entry : regEntries.entrySet()) {
                rawRegistries.put(
                    entry.getKey(),
                    new RegistryDataLoader.NetworkedRegistryData(
                        entry.getValue(),
                        regTags.getOrDefault(entry.getKey(), TagNetworkSerialization.NetworkPayload.EMPTY)
                    )
                );
            }

            // Build RegistryAccess from Sunrise's Configuration registries + BuiltInRegistries
            RegistryAccess.Frozen builtIn = RegistryAccess.fromRegistryOfRegistries(BuiltInRegistries.REGISTRY);
            List<Registry.PendingTags<?>> pendingStaticTags = new ArrayList<>();
            for (var entry : regTags.entrySet()) {
                if (!entry.getValue().isEmpty() && !RegistrySynchronization.isNetworkable(entry.getKey())) {
                    pendingStaticTags.add(resolveRegistryTags(builtIn, entry.getKey(), entry.getValue()));
                }
            }
            List<net.minecraft.core.HolderLookup.RegistryLookup<?>> context =
                net.minecraft.tags.TagLoader.buildUpdatedLookups(builtIn, pendingStaticTags);
            pendingStaticTags.forEach(Registry.PendingTags::apply);
            RegistryAccess.Frozen loaded = RegistryDataLoader.load(
                rawRegistries,
                ResourceProvider.EMPTY,
                context,
                RegistryDataLoader.SYNCHRONIZED_REGISTRIES,
                Runnable::run
            ).join();
            RegistryAccess.Frozen combined = new RegistryAccess.ImmutableRegistryAccess(
                java.util.stream.Stream.concat(
                    builtIn.registries(),
                    loaded.registries()
                )
            ).freeze();

            ProtocolInfo<ClientGamePacketListener> playClientbound =
                GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(combined));
            ProtocolInfo<net.minecraft.network.protocol.game.ServerGamePacketListener> playServerbound =
                GameProtocols.SERVERBOUND_TEMPLATE.bind(
                    RegistryFriendlyByteBuf.decorator(combined),
                    new GameProtocols.Context() {
                        @Override
                        public boolean hasInfiniteMaterials() {
                            return false;
                        }

                        @Override
                        public boolean canUseCommandBlocks() {
                            return false;
                        }
                    }
                );

            // 4. Play: decode packets for ~2 seconds (login, chunks, position, inventory, entities, commands)
            PalettedContainerFactory containerFactory = PalettedContainerFactory.create(combined);
            boolean sawLogin = false;
            boolean sawPosition = false;
            int chunksVerified = 0;
            int totalPlay = 0;
            long deadline = System.currentTimeMillis() + 3000;
            socket.setSoTimeout(500);
            while (System.currentTimeMillis() < deadline) {
                Packet<? super ClientGamePacketListener> pkt;
                try {
                    pkt = client.recvPacket(playClientbound);
                } catch (java.net.SocketTimeoutException timeout) {
                    if (sawLogin && sawPosition && totalPlay >= 10) {
                        break;
                    }
                    continue;
                }
                totalPlay++;
                String cls = pkt.getClass().getSimpleName();
                playCounts.merge(cls, 1, Integer::sum);
                if (pkt instanceof ClientboundLoginPacket) {
                    sawLogin = true;
                } else if (pkt instanceof ClientboundLevelChunkWithLightPacket chunkPkt) {
                    FriendlyByteBuf sectionBuf = new FriendlyByteBuf(chunkPkt.chunkData().getReadBuffer());
                    while (sectionBuf.readableBytes() > 0) {
                        LevelChunkSection sec = new LevelChunkSection(containerFactory);
                        sec.read(sectionBuf);
                    }
                    chunksVerified++;
                } else if (pkt instanceof ClientboundPlayerPositionPacket pos) {
                    sawPosition = true;
                    client.sendPacket(
                        playServerbound,
                        new ServerboundAcceptTeleportationPacket(
                            pos.id(),
                            pos.change().position().x,
                            pos.change().position().y,
                            pos.change().position().z,
                            pos.change().yRot(),
                            pos.change().xRot()
                        )
                    );
                    client.sendPacket(
                        playServerbound,
                        new ServerboundMovePlayerPacket.Pos(
                            pos.change().position().x,
                            pos.change().position().y,
                            pos.change().position().z,
                            true,
                            false
                        )
                    );
                } else if (pkt instanceof ClientboundKeepAlivePacket ka) {
                    client.sendPacket(playServerbound, new ServerboundKeepAlivePacket(ka.getId()));
                }
            }

            if (!sawLogin || !sawPosition) {
                throw new AssertionError("Did not receive Play Login + PlayerPosition: sawLogin=" + sawLogin + " sawPosition=" + sawPosition + " play=" + playCounts);
            }

            System.out.println("{\"passed\":true,\"staged_compression\":" + stagedThreshold
                + ",\"login_options\":" + loginOptions
                + ",\"login_packets\":" + loginCounts.size()
                + ",\"config_packets\":" + configCounts.size()
                + ",\"play_packet_types\":" + playCounts.size()
                + ",\"play_packets_total\":" + totalPlay
                + ",\"chunks_verified\":" + chunksVerified
                + ",\"saw_login\":" + sawLogin
                + ",\"saw_position\":" + sawPosition
                + "}");
        }
    }
}
