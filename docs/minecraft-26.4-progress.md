# Minecraft 26.4 implementation progress

## Scope and issue status

Minecraft 26.4 is being delivered through one consolidated change tracked by [#8276](https://github.com/sunrise-org/sunrise/issues/8276), which lists 182 issues.

- [#8100 Ice Balls](https://github.com/sunrise-org/sunrise/issues/8100): implemented. All currently testable acceptance requirements have targeted automated coverage.
- [#8099 Frostbite](https://github.com/sunrise-org/sunrise/issues/8099): partially implemented. Its natural Ice Caves spawn witness is covered; Frostbite's Brittle Ice interaction depends on [#8102](https://github.com/sunrise-org/sunrise/issues/8102) and remains incomplete.
- The other 180 issues in #8276 remain pending.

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
| #8099 | Frostbite interaction with Brittle Ice | Requires #8102 Brittle Ice | Blocked; incomplete |

## Verification record

Targeted vanilla checks passed for Ice Ball behavior (7/7 witnesses), Frostbite AI (9 scenarios, 1,251/1,251 ticks), freezing behavior (48/48 commands), spawn rules (20,403 cases over 88 entity types), Frostbite finalize-spawn (24,000 cases), model and animation (111 cases across three layers), loot (17/17), and dynamic support across 239 states. The resource-backed 26.4 terrain-generation regression passed.

Registry, command-argument, convention-tag, entity-class, protocol, and 26.4 fixture checks passed. Focused synchronization coverage verifies the 26.4 Zombie and Zombie Villager field slots and types. A copied save containing a Zombie Villager loaded without reproducing the reported slot-20 panic; the original affected save was unavailable.

Manual gameplay retesting passed for Ice Balls, Frostbite, and freezing. Audio playback and live advancement-toast presentation were not confirmed in an audio-enabled gameplay session; their behavior has automated coverage.

## Known limitations and unverified checks

- Twelve unrelated placed-feature decoders still reject 26.4 generation fields and can affect terrain generation.
- The seed-0 Ice Caves full-chunk differential still reports 475 block differences across three nearby chunks: shared ore placement, terrain/carver or neighboring-feature behavior, and density-driven surface replacement. No difference has been proven to arise from missing Ice Caves feature data. Full terrain parity is not claimed; the exact 475-cell source breakdown remains unverified.
- Seed-0 water parity was checked only in the three existing Ice Caves witness chunks. The two manually created worlds' seed/coordinate metadata was not available for differential comparison.
- Biome transition boundaries, surface-height boundaries, and Ice Caves feature continuity across chunk edges do not yet have dedicated differential fixtures.
- The latest workspace test run reported 890 passed, 2 failed, and 354 ignored. The two failures are tracker metadata tests in code unchanged from the upstream base.
- Required Clippy warning gates reported warnings in unchanged upstream files. `pr_ready.py --quick` did not complete. Neither result is reported as a pass.
- Recovery of the original save that showed the slot-20 panic remains unverified. The corrected field layout has a regression test, and a copied Zombie Villager save loaded without reproducing the panic.

## Saved-world synchronization investigation

See [minecraft-26.4-saved-world-sync-crash.md](minecraft-26.4-saved-world-sync-crash.md) for the technical diagnosis and verification limits. The 26.4 Zombie conversion field occupies synchronized slot 19; Zombie Villager's own fields follow at slots 20–22. The corrected layout is covered by a typed regression test.
