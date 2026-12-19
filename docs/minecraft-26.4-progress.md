# Minecraft 26.4 implementation progress

## Scope and issue status

Minecraft 26.4 is being delivered through one consolidated change tracked by [#8276](https://github.com/sunrise-org/sunrise/issues/8276), which lists 182 issues.

- [#8100 Ice Balls](https://github.com/sunrise-org/sunrise/issues/8100): implemented. All currently testable acceptance requirements have targeted automated coverage.
- [#8099 Frostbite](https://github.com/sunrise-org/sunrise/issues/8099): implemented, including natural Ice Caves spawning and `#minecraft:does_not_break_brittle_ice` exemption.
- [#8096 Ice Caves](https://github.com/sunrise-org/sunrise/issues/8096): checkpointed with natural biome selection, features, Frostbite spawn, and sampled water parity; broader terrain-density discrepancies remain documented.
- [#8102 Brittle Ice](https://github.com/sunrise-org/sunrise/issues/8102): implemented. Cracking, 24-tick cooldown, 6-direction propagation, water + horizontal Blue Ice formation, entity exemptions, Shulker/Armor Stand/mob griefing, lily pad survival, golem floor exclusion, and Silk Touch loot have unit and vanilla 26.4 differential coverage.
- [#8108 Frosted Ice vibrations](https://github.com/sunrise-org/sunrise/issues/8108): implemented. Aging (`age=0..2 -> age+1`) emits `minecraft:block_change` (frequency 11) with pre-increment state; melting (`age=3 -> water` / evaporating `air`) emits `minecraft:block_destroy` (frequency 12) before replacement.
- [#8106 Snow Layers on Packed Ice](https://github.com/sunrise-org/sunrise/issues/8106): verified against Vanilla 26.4 RC1. Already satisfied by Sunrise's data-driven `cannot_support_snow_layer` / `support_override_snow_layer` tag checks; added unit and live parity coverage.
- [#8105 Mushroom placement in bright light](https://github.com/sunrise-org/sunrise/issues/8105): implemented. Placement/survival uses `can_support_center` at any light level; `randomTick` spreading keeps `< 13` unless substrate overrides it.
- [#8112 Mob fall damage after falling through lava](https://github.com/sunrise-org/sunrise/issues/8112): implemented. Mobs that start a tick in lava halve accumulated fall distance (`* 0.5`) before landing damage/dust.
- [#8114 Pig and Strider boost duration](https://github.com/sunrise-org/sunrise/issues/8114): implemented. `ItemBasedSteering.boost` draws inclusive `140..=700` ticks (down from 26.3's `140..=980`).
- [#8115 Fire break extinguish sound (MC-312766)](https://github.com/sunrise-org/sunrise/issues/8115): implemented. Fire and Soul Fire emit level event `2001` (`block.fire.extinguish`, no debris) on player break, support loss, mob break, and water spread instead of legacy `1009`.
- [#8217 Restore Ender Dragon dives and flight control](https://github.com/sunrise-org/sunrise/issues/8217): implemented and manually verified. Restored `ydd * 0.1` vertical acceleration (`MC-197201`, `MC-271336`, `MC-271337`, `MC-272431`) and same-tick phase-transition re-tick in `EnderDragon.aiStep`.
- [#8218 Ignore dragon when testing its own fireball for collision](https://github.com/sunrise-org/sunrise/issues/8218): implemented and manually verified. Mapped dragon-part synthetic targets (`SPECIAL..SPECIAL+8`) to the resident dragon's entity graph (`EnderDragonPart.getGraphRoot`), added dragon UUID resolution for fireball `Owner`, and aligned `DragonFireball.onHit` with 26.4 RC1 (`MC-227327`).
- [#8243 Discard fireballs beyond vanilla vertical bounds](https://github.com/sunrise-org/sunrise/issues/8243): implemented and manually verified. Added server-side `AbstractHurtingProjectile.killIfTooHigh` / `killFromHeight` (`blockY > maxY + 30`) before movement for `DragonFireball`, `SmallFireball`, `LargeFireball`, `WitherSkull`, `WindCharge`, and `BreezeWindCharge` (`MC-297931`), including verified explosion, wind burst, and clean-discard effects.
- [#8107 Snowball knockback on players](https://github.com/sunrise-org/sunrise/issues/8107): implemented and manually verified. Added `#minecraft:knocks_back_players_even_with_zero_damage` weapon-tag gating on `Player.hurtServer`, zero-damage shield blocking without durability wear (`LivingEntity.applyItemBlocking`), projectile velocity-based knockback direction, and host/guest multiplayer PvP routing & attribution.
- The remaining 168 issues in #8276 remain pending.

The Sunrise version and launcher switching are outside this implementation.

## Vanilla reference

Behavior was checked against official Minecraft Java Edition 26.4 RC1 source, prepared vanilla resources, and vanilla differential harnesses. Relevant sources include `IceBallItem`, `IceBall`, `ThrowableBallProjectile`, `Frostbite`, `FreezingMobEffect`, and the entity freezing and synchronization implementations. Proprietary game files are not part of the repository.

## Implementation summary

The 26.4 foundation updates registry, protocol, generator, versioned resource inputs, entity metadata, and supporting compatibility code. Ice Balls are registered as an item and projectile with player, Frostbite, and dispenser launch paths; vanilla damage scaling, impacts, sounds, particles, and advancement behavior are implemented. Frostbite has its entity, combat and AI behavior, freezing interactions, spawning rules, attributes, loot, sounds, model, animations, and rendering integration.

Freezing follows vanilla's active-effect tick, accumulation, thaw, damage, fire-immunity, wearable-immunity, and synchronized-state rules. Zombie-family freezing conversions and Frostbite water conversion follow the 26.4 behavior. Zombie Villager synchronized fields account for Zombie's added 26.4 field.

Terrain settings use vanilla's 26.4 material-rule structure and upscale modes. Icicle collision geometry matches the vanilla shape representation.

## Acceptance requirement to test coverage

| Issue | Acceptance behavior | Automated coverage and outcome | Status |
| --- | --- | --- | --- |
| #8100 | Player, Frostbite, and dispenser throws; projectile motion and item use | Vanilla differential item-use, mob AI, and dispenser witnesses passed | Complete |
| #8100 | Speed-scaled damage, knockback, shield, Thorns, armor, Wither, and perched Ender Dragon | Seven Ice Ball differential witnesses passed, including these interactions | Complete |
| #8100 | Entity and block impacts, sound event/category, particles, silence | Differential and client regressions cover impact events, categories, the eight item particles, and silent projectiles | Complete |
| #8100 | Frostbite direct-hit kill advancement and toast | Vanilla advancement-condition witness and client toast regression cover condition, title, description, icon, and reset behavior | Complete |
| #8099 | Adult/baby entity, attributes, equipment, loot, models, animations, rendering, parrot imitation | Spawn/finalize, loot, model/animation, renderer-shadow, equipment, and focused unit regressions passed | Complete for implemented requirements |
| #8099 | Melee freezing, ranged Ice Balls, target selection, difficulty, range switching, and no-ammo behavior | Nine Frostbite AI scenarios matched vanilla for 1,251/1,251 ticks | Complete |
| #8099 | Freezing accumulation, thaw, damage, armor/fire interactions, and synchronization | Freezing differential passed 48/48 commands; burning-freezing witness passed; resource-backed freeze and conversion regressions passed | Complete |
| #8099 | Zombie/Husk/Drowned conversion, Frostbite immunity, water conversion, powder-snow behavior | Focused conversion, spawn, and finalize-spawn tests passed; spawn-rule coverage exercised 20,403 cases over 88 entity types | Complete for implemented requirements |
| #8096 | Natural Ice Caves biome selection and representative feature placement | Seed-0 biome and feature witnesses passed; Noise/Surface/Carvers snapshots exercised three natural Ice Caves chunks | Partial; shared terrain differences remain |
| #8096 | Aquifer water and Ice Caves terrain against vanilla | Seed-0 Ice Caves cells in three chunks had no water-cell differences; full chunk differential reports 475 non-water block differences | Water verified for samples; terrain parity incomplete |
| #8096 | Natural Frostbite spawning in Ice Caves | Seed-0 natural spawn witness matched vanilla | Complete for tested spawn witness |
| #8099 | Natural spawning in Ice Caves | Seed-0 natural Frostbite spawn witness matched vanilla | Complete for tested spawn witness |
| #8099 | Frostbite interaction with Brittle Ice | Exempt via `#minecraft:does_not_break_brittle_ice`; verified in `tools/test_brittle_ice_parity.py` and `sunrise-items` unit test | Complete |
| #8102 | Brittle Ice cracking, 24-tick cooldown, 6-direction non-recursive propagation, sound & 0→1 particle | `sunrise-world` daily unit test and `tools/test_brittle_ice_parity.py` matched vanilla 26.4 for live zombie, down-attached shulker, and armor stand | Complete |
| #8102 | Water + horizontal Blue Ice formation vs vertical non-formation, no fizz | `sunrise-world` daily unit test and `tools/test_brittle_ice_parity.py` matched vanilla 26.4 | Complete |
| #8102 | Exempt Frostbite/Stray, `mob_griefing`, lily pad survival, `LEGACY_IRON_GOLEM` exclusion, Silk Touch loot & air-melt override | `tools/test_brittle_ice_parity.py`, `sunrise-items`, `sunrise-sim`, `sunrise-world`, and `sunrise-gameplay` player sneak/spectator/spawn-protection tests passed | Complete |
| #8276 | 26.4 fluid source-vs-flowing classification (`BuiltInRegistries.FLUID` collapse) & uncontained water spreading | `sunrise-world` unit & `fluid_tick` tests (`6/6`), `tools/test_brittle_ice_parity.py` (`276/276`), and two-seed Vanilla 26.4 RC1 water-count checks (`0` vs `0` above sea level) passed | Complete |
| #8108 | Frosted Ice intermediate aging (`block_change`), final melt (`block_destroy` incl. evaporating dims), neighbor propagation, vibration timing & wool occlusion | `sunrise-world` daily unit test and `tools/test_frosted_ice_parity.py` matched Vanilla 26.4 RC1 (`s1` freq `11`, `s3` freq `12`, wool-occluded `s2` inactive); shared `ice_melt` change preserves ordinary `IceBlock.melt` (`tick.rs:395`) | Complete (RNG timing limitation noted below) |
| #8106 | Snow Layers on Packed Ice & ice variants, stacking (`layers=1..8`), and support removal | `sunrise-world` daily unit test (`snow_layers_follow_26_4_ice_support_rules`) and `tools/test_snow_layer_ice_parity.py` (`72/72` commands matched Vanilla 26.4 RC1) | Complete (automated + manual verified) |
| #8105 | Mushroom placement in bright light vs `randomTick` light/substrate spread rules | `sunrise-world` daily test `mushroom_placement_and_spread_rules_26_4` and `tools/test_batch_264_parity.py` (matched Vanilla 26.4 RC1) | Complete (automated + manual verified) |
| #8112 | Mob fall damage halved when falling through lava | `sunrise-sim` daily test `a_strider_landing_in_lava_takes_no_fall_damage` and `tools/test_batch_264_parity.py` (air Pig `4.0f`, lava Pig `10.0f`, Strider `20.0f`) | Complete (automated + manual verified) |
| #8114 | Mounted Pig & Strider boost duration `140..=700` & in-progress rejection | `sunrise-sim` unit test `boost_duration_uses_26_4_range_and_rejects_in_progress` (200 seeds each) + 26.4 RC1 `ItemBasedSteering` bytecode check (`nextIntBetweenInclusive(140, 700)`) | Complete (automated + manual verified) |
| #8115 | Fire & Soul Fire break extinguish sound via level event `2001` (MC-312766) incl. support loss & water spread | `sunrise-world` daily tests `player_breaks_fire_with_extinguish_not_generic_break_event` and `fire_break_on_support_loss_and_water_spread_emits_2001` + `gameplay-facts.json` (`block.fire.extinguish`, `spawn_terrain_particles = false`) | Complete (audio playback verification pending; muted client) |
| #8217 | Ender Dragon dives & flight control (`ydd * 0.1`, same-tick phase-transition re-tick) | `sunrise-gameplay` dragon unit suite (`33/33`) and `tools/test_dragon_264_parity.py` (registered under `mobs` via `dragon_*`; `Pos[1]` `129850`/`123622` and `Motion[1]` `-137`/`-927` matched Vanilla 26.4 RC1 bit-for-bit) | Complete (automated + manual verified) |
| #8218 | Dragon fireball ignores owner dragon parts during flight, preserves valid target/block hits | `sunrise-sim` `control_a_dragon_fireball_*` (`3/3`) and `tools/test_dragon_264_parity.py` (owner fireball passes active dragon body and hits wall; non-owner hits dragon part immediately) | Complete (automated + manual verified) |
| #8243 | Hurting projectiles discarded/exploded/burst beyond `maxY + 30` and discarded below `minY - 64` | `tools/test_dragon_264_parity.py` (`24/24` bound checks + `13/13` `killFromHeight` explosion/burst/clean-discard effect witnesses across `dragon_fireball`, `small_fireball`, `fireball`, `wither_skull`, `wind_charge`, and `breeze_wind_charge` matched Vanilla 26.4 RC1 bit-for-bit) | Complete (automated + manual verified) |
| #8107 | Snowball knockback hitting players (zero-damage tag gate, shield blocking with 0 durability wear, velocity knockback direction, host/guest PvP) | `sunrise-sim` daily test `zero_damage_knockback_and_shield_blocking_match_26_4` (`2/2` hurt tests + `7/7` ice ball/fireball regressions) and `tools/test_snowball_knockback_parity.py` (registered in `tools/test_areas.toml`; live 2-client server verified Survival knockback `x: 8500 -> 9487`, untagged item gate, Egg rejection, PvP off/on, Creative immunity, and Blaze 3-damage Vanilla parity `170`) | Complete (automated + manual verified) |

## Verification record

Targeted vanilla checks passed for Ice Ball behavior (7/7 witnesses), Frostbite AI (9 scenarios, 1,251/1,251 ticks), freezing behavior (48/48 commands), spawn rules (20,403 cases over 88 entity types), Frostbite finalize-spawn (24,000 cases), model and animation (111 cases across three layers), loot (17/17), and dynamic support across 239 states. The resource-backed 26.4 terrain-generation regression passed.

Registry, command-argument, convention-tag, entity-class, protocol, and 26.4 fixture checks passed. Focused synchronization coverage verifies the 26.4 Zombie and Zombie Villager field slots and types. A copied save containing a Zombie Villager loaded without reproducing the reported slot-20 panic; the original affected save was unavailable.

Manual gameplay retesting passed for Ice Balls, Frostbite, freezing, Brittle Ice (#8102), Frosted Ice vibrations (#8108), Snow Layers on Packed Ice (#8106), Mushroom placement (#8105), Lava fall damage (#8112), Pig/Strider boost (#8114), Fire break extinguishing (#8115, visual/state only), Ender Dragon flight/fireball/vertical-bounds (#8217, #8218, #8243), Snowball knockback (#8107), and the 26.4 fluid source-vs-flowing fix (verified on jungle seed `-564661581522231229`). Audio playback (including `#8115` extinguish sound) and live advancement-toast presentation remain pending in an audio-enabled gameplay session; their events and facts have automated coverage.

## Known limitations and unverified checks

- **26.4 Login protocol (`ClientboundLoginFinishedPacket` + staged compression):** Updated `LoginFinished` (Login Clientbound ID `2`) to carry the 26.4 1-byte `options` flag field (`FLAG_ENCRYPTION = 1`, `FLAG_COMPRESSION = 2`) and staged `ClientboundSetupCompressionPacket` until `LoginFinished` activates compression after `LoginAcknowledged`. Verified via `sunrise-protocol` unit tests (`4/4`) and live Vanilla 26.4 RC1 login with default `network-compression-threshold=256`.
- **Play-phase protocol migration blocker:** After completing 26.4 Login and Configuration against Vanilla 26.4 RC1, entering Play fails because Play-phase packet IDs shifted in 26.4 (e.g., Vanilla sends `ClientboundLoginPacket` as Play ID `51`, which Sunrise's 26.3 table decodes as `low_disk_space_warning`). Full Play-phase wire interoperability with a live Vanilla 26.4 RC1 server requires a dedicated 26.4 Play protocol ID & codec migration task.
- Twelve unrelated placed-feature decoders still reject 26.4 generation fields and can affect terrain generation.
- For `#8108` Frosted Ice vibrations, `tools/test_frosted_ice_parity.py` compares RNG-independent vibration outcomes (`activated`, `power=12`, `last_vibration_frequency` `11`/`12`, and wool occlusion) rather than exact tick numbers because live flat-world servers drift on the random `60..120` tick initial delay during chunk startup. Exact tick-level parity is not claimed without a seeded-RNG harness.
- The seed-0 Ice Caves full-chunk differential still reports 475 block differences across three nearby chunks: shared ore placement, terrain/carver or neighboring-feature behavior, and density-driven surface replacement. No difference has been proven to arise from missing Ice Caves feature data. Full terrain parity is not claimed; the exact 475-cell source breakdown remains unverified.
- Seed-0 water parity was checked only in the three existing Ice Caves witness chunks. The two manually created worlds' seed/coordinate metadata was not available for differential comparison.
- Biome transition boundaries, surface-height boundaries, and Ice Caves feature continuity across chunk edges do not yet have dedicated differential fixtures.
- The latest workspace test run reported 890 passed, 2 failed, and 354 ignored. The two failures are tracker metadata tests in code unchanged from the upstream base.
- Required Clippy warning gates reported warnings in unchanged upstream files. `pr_ready.py --quick` did not complete. Neither result is reported as a pass.
- Recovery of the original save that showed the slot-20 panic remains unverified. The corrected field layout has a regression test, and a copied Zombie Villager save loaded without reproducing the panic.

## Saved-world synchronization investigation

See [minecraft-26.4-saved-world-sync-crash.md](minecraft-26.4-saved-world-sync-crash.md) for the technical diagnosis and verification limits. The 26.4 Zombie conversion field occupies synchronized slot 19; Zombie Villager's own fields follow at slots 20–22. The corrected layout is covered by a typed regression test.
