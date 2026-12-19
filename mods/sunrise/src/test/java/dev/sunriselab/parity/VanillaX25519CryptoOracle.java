package dev.sunriselab.parity;

import java.nio.charset.StandardCharsets;
import java.security.KeyPair;
import java.security.KeyPairGenerator;
import java.security.SecureRandom;
import java.security.spec.NamedParameterSpec;
import java.util.HexFormat;
import javax.crypto.Cipher;
import javax.crypto.KeyAgreement;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.util.crypto.PublicPeerInfo;
import net.minecraft.util.crypto.SessionCommonInfo;
import net.minecraft.util.crypto.SessionKeyExchange;
import net.minecraft.util.crypto.SessionKeys;
import net.minecraft.util.crypto.StreamCryptoUtils;

/**
 * Authoritative Vanilla 26.4 RC1 X25519 key-exchange & stream-cipher oracle.
 *
 * Generates real X25519 keypairs via JCA, derives SessionKeys through Vanilla's
 * SessionKeyExchange, computes integrityDigest, authDigest, IV pair, and directional
 * AES-128-CFB8 ciphertexts, and emits a JSON vector for Sunrise's Rust probe to verify
 * bit-for-bit.
 */
public final class VanillaX25519CryptoOracle {
    private static String hex(byte[] bytes) {
        return HexFormat.of().formatHex(bytes);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();

        KeyPairGenerator kpg = KeyPairGenerator.getInstance("XDH");
        kpg.initialize(NamedParameterSpec.X25519, new SecureRandom());
        KeyPair serverPair = kpg.generateKeyPair();

        int protocolVersion = SharedConstants.getProtocolVersion();
        long salt = 0x123456789ABCDEF0L;
        String serverId = "server";
        String clientName = "Steve";
        boolean authRequested = true;

        SessionKeyExchange clientEx = SessionKeyExchange.createClientSide(clientName, protocolVersion, salt, authRequested);
        PublicPeerInfo serverInfo = new PublicPeerInfo(serverPair.getPublic(), serverId);
        SessionKeys clientKeys = clientEx.createSessionKeys(serverInfo);

        KeyAgreement ka = KeyAgreement.getInstance("XDH");
        ka.init(serverPair.getPrivate(), NamedParameterSpec.X25519);
        ka.doPhase(clientEx.publicKey(), true);
        byte[] sharedSecret = ka.generateSecret();

        byte[] clientSig = clientKeys.computeIntegrityDigest();
        String clientAuth = clientKeys.computeKeysAuthenticationDigest();

        var ivPair = new StreamCryptoUtils.IVGenerator(clientSig).generatePair();
        byte[] plaintext = "Sunrise-26.4-X25519-Wire-Test-Payload-0123456789".getBytes(StandardCharsets.UTF_8);

        Cipher s2cEnc = StreamCryptoUtils.getCipher(Cipher.ENCRYPT_MODE, clientKeys.streamAToB(), ivPair.serverToClient());
        byte[] s2cCt = s2cEnc.update(plaintext);

        Cipher c2sEnc = StreamCryptoUtils.getCipher(Cipher.ENCRYPT_MODE, clientKeys.streamBToA(), ivPair.clientToServer());
        byte[] c2sCt = c2sEnc.update(plaintext);

        System.out.println("{"
            + "\"protocol_version\":" + protocolVersion
            + ",\"salt\":" + salt
            + ",\"server_id\":\"" + serverId + "\""
            + ",\"client_name\":\"" + clientName + "\""
            + ",\"auth_requested\":" + authRequested
            + ",\"server_spki_hex\":\"" + hex(serverPair.getPublic().getEncoded()) + "\""
            + ",\"client_spki_hex\":\"" + hex(clientEx.publicKey().getEncoded()) + "\""
            + ",\"shared_secret_hex\":\"" + hex(sharedSecret) + "\""
            + ",\"stream_a_to_b_hex\":\"" + hex(clientKeys.streamAToB().getEncoded()) + "\""
            + ",\"stream_b_to_a_hex\":\"" + hex(clientKeys.streamBToA().getEncoded()) + "\""
            + ",\"integrity_digest_hex\":\"" + hex(clientSig) + "\""
            + ",\"auth_digest\":\"" + clientAuth + "\""
            + ",\"s2c_iv_hex\":\"" + hex(ivPair.serverToClient().getIV()) + "\""
            + ",\"c2s_iv_hex\":\"" + hex(ivPair.clientToServer().getIV()) + "\""
            + ",\"plaintext_hex\":\"" + hex(plaintext) + "\""
            + ",\"s2c_ct_hex\":\"" + hex(s2cCt) + "\""
            + ",\"c2s_ct_hex\":\"" + hex(c2sCt) + "\""
            + "}");
    }
}
