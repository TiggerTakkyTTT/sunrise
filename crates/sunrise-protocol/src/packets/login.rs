//! Login state: offline/online hello, encryption request, compression,
//! login plugin queries and the finished game profile.
use crate::{
    Result,
    buf::{
        Bool, Byte, Bytes, BytesN, Codec, Ident, Long, Opt, Reader, RestN, Str, StrN, Uuid, VarInt,
    },
    packet, packet_enum,
    packets::Empty,
    retained::OwnedHeap,
};
use sunrise_core::{profile::AccountProperty, vanilla_bytes::Writer};

/// Fixed-size raw byte array codec (`ByteBufCodecs.fixedSizeByteArray`, no VarInt length prefix).
pub(crate) struct FixedBytes<const N: usize>;
impl<const N: usize> Codec<[u8; N]> for FixedBytes<N> {
    fn read(r: &mut Reader) -> Result<[u8; N]> {
        let slice = r.bytes(N)?;
        let mut out = [0u8; N];
        out.copy_from_slice(slice);
        Ok(out)
    }
    fn write(v: &[u8; N], w: &mut Writer) {
        w.data.extend_from_slice(v);
    }
}

/// The network form of authlib's profile property.
pub(crate) struct PropertyCodec;

impl Codec<AccountProperty> for PropertyCodec {
    fn read(r: &mut Reader) -> Result<AccountProperty> {
        Ok(AccountProperty {
            name: StrN::<64>::read(r)?,
            value: Str::read(r)?,
            signature: Opt::<StrN<1024>>::read(r)?,
        })
    }

    fn write(v: &AccountProperty, w: &mut Writer) {
        StrN::<64>::write(&v.name, w);
        Str::write(&v.value, w);
        Opt::<StrN<1024>>::write(&v.signature, w);
    }
}

impl OwnedHeap for AccountProperty {
    fn owned_heap_bytes(&self) -> usize {
        self.name
            .owned_heap_bytes()
            .saturating_add(self.value.owned_heap_bytes())
            .saturating_add(self.signature.owned_heap_bytes())
    }
}

packet!(
    /// ByteBufCodecs.GAME_PROFILE.
    GameProfile {
        uuid: u128 => Uuid,
        name: String => StrN<16>,
        properties: Vec<AccountProperty> => crate::buf::List<PropertyCodec>,
    }
);
packet!(Disconnect { reason_json: String => StrN<262144> });
packet!(Hello {
    salt: i64 => Long,
    server_id: String => StrN<20>,
    public_key: Vec<u8> => BytesN<{ crate::x25519::MAX_X509_XDH_KEY_BYTES }>,
    should_authenticate: bool => Bool,
});
/// `ConnectionOptionsPacket.FLAG_ENCRYPTION` (26.4).
pub const FLAG_ENCRYPTION: i8 = 1;
/// `ConnectionOptionsPacket.FLAG_COMPRESSION` (26.4).
pub const FLAG_COMPRESSION: i8 = 2;
packet!(LoginFinished {
    profile: GameProfile => GameProfile,
    session: u128 => Uuid,
    options: i8 => Byte,
});
packet!(Compression { threshold: i32 => VarInt });
/// `ClientboundCustomQueryPacket.MAX_PAYLOAD_SIZE` and `ServerboundCustomQueryAnswerPacket.MAX_PAYLOAD_SIZE`.
pub const MAX_QUERY_PAYLOAD: usize = 1_048_576;
packet!(CustomQuery {
    transaction: i32 => VarInt,
    channel: String => Ident,
    data: Vec<u8> => RestN<MAX_QUERY_PAYLOAD>,
});
packet!(CookieRequest { key: String => Ident });
packet!(ApplyOptions { options: i8 => Byte });

packet_enum!(Clientbound, crate::ids::login::clientbound {
    Disconnect(Disconnect) = LOGIN_DISCONNECT,
    Hello(Hello) = KEY,
    LoginFinished(LoginFinished) = LOGIN_FINISHED,
    Compression(Compression) = SETUP_COMPRESSION,
    CustomQuery(CustomQuery) = CUSTOM_QUERY,
    CookieRequest(CookieRequest) = COOKIE_REQUEST,
    ApplyOptions(ApplyOptions) = APPLY_OPTIONS,
});

packet!(ServerHello { name: String => StrN<16>, uuid: u128 => Uuid });
packet!(Key {
    public_key: Vec<u8> => BytesN<{ crate::x25519::MAX_X509_XDH_KEY_BYTES }>,
    signature: [u8; 32] => FixedBytes<32>,
});
packet!(CustomQueryAnswer {
    transaction: i32 => VarInt,
    payload: Option<Vec<u8>> => Opt<RestN<MAX_QUERY_PAYLOAD>>,
});
packet!(CookieResponse { key: String => Ident, payload: Option<Vec<u8>> => Opt<Bytes> });

packet_enum!(Serverbound, crate::ids::login::serverbound {
    Hello(ServerHello) = HELLO,
    Key(Key) = KEY,
    CustomQueryAnswer(CustomQueryAnswer) = CUSTOM_QUERY_ANSWER,
    LoginAcknowledged(Empty) = LOGIN_ACKNOWLEDGED,
    CookieResponse(CookieResponse) = COOKIE_RESPONSE,
    OptionsApplied(Empty) = OPTIONS_APPLIED,
});

// Generated retained-allocation traversals; regenerate with protocol-retained-gen.
impl crate::retained::OwnedHeap for PropertyCodec {
    fn owned_heap_bytes(&self) -> usize {
        let Self = self;
        0usize
    }
}
// End generated retained traversals.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packets::round_trip;

    #[test]
    fn login_round_trips() {
        let profile = GameProfile {
            uuid: crate::crypto::offline_uuid("Sunrise"),
            name: "Sunrise".into(),
            properties: vec![AccountProperty {
                name: "textures".into(),
                value: "e30=".into(),
                signature: None,
            }],
        };
        for p in [
            Clientbound::Disconnect(Disconnect {
                reason_json: "{\"text\":\"bye\"}".into(),
            }),
            Clientbound::Hello(Hello {
                salt: 0x0102_0304_0506_0708,
                server_id: "server".into(),
                public_key: crate::x25519::encode_x25519_spki(&[1u8; 32]),
                should_authenticate: true,
            }),
            Clientbound::LoginFinished(LoginFinished {
                profile,
                session: 7,
                options: FLAG_COMPRESSION,
            }),
            Clientbound::Compression(Compression { threshold: 256 }),
            Clientbound::CustomQuery(CustomQuery {
                transaction: 3,
                channel: "velocity:player_info".into(),
                data: vec![1],
            }),
            Clientbound::CookieRequest(CookieRequest { key: "a:b".into() }),
            Clientbound::ApplyOptions(ApplyOptions {
                options: FLAG_ENCRYPTION,
            }),
        ] {
            round_trip(p, Clientbound::encode, Clientbound::decode);
        }
        for p in [
            Serverbound::Hello(ServerHello {
                name: "Sunrise".into(),
                uuid: 1,
            }),
            Serverbound::Key(Key {
                public_key: crate::x25519::encode_x25519_spki(&[9u8; 32]),
                signature: [8u8; 32],
            }),
            Serverbound::CustomQueryAnswer(CustomQueryAnswer {
                transaction: 3,
                payload: None,
            }),
            Serverbound::LoginAcknowledged(Empty),
            Serverbound::CookieResponse(CookieResponse {
                key: "a:b".into(),
                payload: Some(vec![1]),
            }),
            Serverbound::OptionsApplied(Empty),
        ] {
            round_trip(p, Serverbound::encode, Serverbound::decode);
        }

        // Exact 26.4 wire format for ServerboundKeyPacket: VarInt len + SPKI + raw 32-byte signature (no VarInt prefix).
        let spki = crate::x25519::encode_x25519_spki(&[0xAB; 32]);
        let sig = [0xCD; 32];
        let encoded = Serverbound::Key(Key {
            public_key: spki.clone(),
            signature: sig,
        })
        .encode();
        // 1-byte packet ID (1) + 1-byte VarInt(44) + 44-byte SPKI + 32-byte raw signature = 78 bytes.
        assert_eq!(encoded.len(), 1 + 1 + 44 + 32);
        assert_eq!(encoded[0], crate::ids::login::serverbound::KEY as u8);
        assert_eq!(encoded[1], 44);
        assert_eq!(&encoded[2..46], spki.as_slice());
        assert_eq!(&encoded[46..78], &sig);
        // Truncated signature (31 bytes) must be rejected.
        assert!(Serverbound::decode(crate::ids::login::serverbound::KEY, &encoded[1..77]).is_err());
        // Oversized key (> 384 bytes) must be rejected.
        let mut oversized = vec![0x81, 0x03]; // VarInt 385
        oversized.extend(vec![0u8; 385 + 32]);
        assert!(Serverbound::decode(crate::ids::login::serverbound::KEY, &oversized).is_err());
    }

    #[test]
    fn login_finished_carries_26_4_options_byte() {
        let profile = GameProfile {
            uuid: crate::crypto::offline_uuid("Tester"),
            name: "Tester".into(),
            properties: vec![],
        };
        for options in [
            0,
            FLAG_ENCRYPTION,
            FLAG_COMPRESSION,
            FLAG_ENCRYPTION | FLAG_COMPRESSION,
        ] {
            let packet = Clientbound::LoginFinished(LoginFinished {
                profile: profile.clone(),
                session: 0x0102_0304_0506_0708_090a_0b0c_0d0e_0f10,
                options,
            });
            let wire = packet.encode();
            let mut r = crate::buf::Reader::new(&wire);
            let id = r.varint().unwrap();
            assert_eq!(id, crate::ids::login::clientbound::LOGIN_FINISHED);
            let payload = &wire[wire.len() - r.remaining()..];
            assert_eq!(payload.last().copied(), Some(options as u8));
            assert_eq!(Clientbound::decode(id, payload).unwrap(), packet);
            // Missing the 26.4 options byte must fail decoding.
            assert!(Clientbound::decode(id, &payload[..payload.len() - 1]).is_err());
            // Any extra trailing byte beyond options must fail decoding.
            let mut extra = payload.to_vec();
            extra.push(0);
            assert!(Clientbound::decode(id, &extra).is_err());
        }
    }

    #[test]
    fn rejects_trailing_bytes_and_long_names() {
        let mut body = Serverbound::LoginAcknowledged(Empty).encode();
        body.push(0);
        assert!(Serverbound::decode(3, &body[1..]).is_err());
        let long = Serverbound::Hello(ServerHello {
            name: "x".repeat(17),
            uuid: 0,
        })
        .encode();
        assert!(Serverbound::decode(0, &long[1..]).is_err());
    }

    /// `ClientboundCustomQueryPacket` and `ServerboundCustomQueryAnswerPacket` read what is left
    /// of the packet after their fixed fields as the payload, and refuse more than 1048576 bytes
    /// ("Payload may not be larger than 1048576 bytes"); exactly that many is read.
    #[test]
    fn a_login_query_payload_is_at_most_a_mebibyte() {
        const MAX: usize = 1_048_576;
        let query = |n: usize| {
            Clientbound::CustomQuery(CustomQuery {
                transaction: 3,
                channel: "velocity:player_info".into(),
                data: vec![7; n],
            })
            .encode()
        };
        let answer = |n: usize| {
            Serverbound::CustomQueryAnswer(CustomQueryAnswer {
                transaction: 3,
                payload: Some(vec![7; n]),
            })
            .encode()
        };
        let query_id = crate::ids::login::clientbound::CUSTOM_QUERY;
        let answer_id = crate::ids::login::serverbound::CUSTOM_QUERY_ANSWER;
        for n in [0, 1, MAX] {
            match Clientbound::decode(query_id, &query(n)[1..]).unwrap() {
                Clientbound::CustomQuery(q) => assert_eq!(q.data.len(), n),
                other => panic!("{other:?}"),
            }
            match Serverbound::decode(answer_id, &answer(n)[1..]).unwrap() {
                Serverbound::CustomQueryAnswer(a) => {
                    assert_eq!(a.payload.map(|p| p.len()), Some(n));
                }
                other => panic!("{other:?}"),
            }
        }
        // (Not `unwrap_err`: it would print the whole payload if one were read.)
        let Err(too_big) = Clientbound::decode(query_id, &query(MAX + 1)[1..]) else {
            panic!("a query payload one byte over the cap was read");
        };
        assert!(too_big.0.contains("1048576"), "{too_big:?}");
        let Err(too_big) = Serverbound::decode(answer_id, &answer(MAX + 1)[1..]) else {
            panic!("an answer payload one byte over the cap was read");
        };
        assert!(too_big.0.contains("1048576"), "{too_big:?}");
        // An answer with no payload is still read.
        let none = Serverbound::CustomQueryAnswer(CustomQueryAnswer {
            transaction: 3,
            payload: None,
        })
        .encode();
        assert!(Serverbound::decode(answer_id, &none[1..]).is_ok());
    }
}
