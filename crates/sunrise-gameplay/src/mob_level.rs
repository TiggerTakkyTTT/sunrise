//! What mob code calls on `ServerLevel` and `Level`: the level's data as one borrow, and its services.

use sunrise_core::geometry::Aabb;
use sunrise_items::items::Items;
use sunrise_sim::{
    entities::ItemEntity,
    mobs::Mob,
    store::{
        column::SlotColumn, entity_store::EntityStore, key::EntityKey, occupant::ServerOccupant,
    },
};

/// The level's data a mob family reads and writes, as one borrow of disjoint parts.
pub struct MobParts<'a> {
    pub store: &'a EntityStore<ServerOccupant>,
    pub mobs: &'a mut SlotColumn<Mob>,
    pub dropped: &'a mut SlotColumn<ItemEntity>,
    pub next_entity: u32,
    pub items: &'a Items,
    pub facts: &'a sunrise_items::blocks::BlockFacts,
    pub world: &'a mut sunrise_level::world::World,
    /// `Level.getGameTime`, from the game's `LevelData`.
    pub game_time: i64,
}

/// `Level.getEntitiesOfClass(ItemEntity.class, area)`: the live dropped items whose box meets `area`, in section order.
pub fn dropped_in(
    store: &EntityStore<ServerOccupant>,
    dropped: &SlotColumn<ItemEntity>,
    area: Aabb,
) -> Vec<EntityKey> {
    sunrise_sim::mobs::item_sensor::DroppedItems::new(store, dropped).in_box(area)
}

impl MobParts<'_> {
    /// [`dropped_in`] over this level's parts.
    pub fn dropped_in(&self, area: Aabb) -> Vec<EntityKey> {
        dropped_in(self.store, self.dropped, area)
    }
}

/// What mob code calls on `ServerLevel`, statically dispatched because it runs per mob per tick.
pub trait MobLevel {
    /// The level's data, borrowed for no longer than one statement run between services.
    fn parts(&mut self) -> MobParts<'_>;
    /// Whether mob `key` already ticked this pass (`LivingEntity` ticked mark).
    fn was_ticked(&self, key: EntityKey) -> bool;
    /// `GameRules.RULE_MOBGRIEFING` as `ServerLevel.getGameRules().getBoolean` reads it.
    fn mob_griefing(&self) -> bool;
    /// `EntityMobGriefingEvent`: `ServerLevel.getGameRules` with `rule` read, mods may change it.
    fn entity_grief(&self, entity: u32, rule: bool) -> bool;
    /// `new ItemEntity(level, x, y, z, stack)` added to the level; returns its own random's motion.
    fn spawn_item_own(
        &mut self,
        stack: sunrise_items::items::ItemStack,
        position: [f64; 3],
        pickup_delay: i32,
    ) -> [f64; 3];
    /// The item entity `ServerLevel.addFreshEntity` just added, unless a mod kept it out.
    fn just_spawned_item(&mut self) -> Option<&mut ItemEntity>;
    /// `Entity.getUUID` of a mob, made up and stored for a new one.
    fn mob_uuid(&mut self, id: u32) -> [i32; 4];
    /// `Level.playSound` at a position.
    fn play_sound(&mut self, event: &str, at: [f64; 3], volume: f32, pitch: f32);
    /// `LivingEntity.onItemPickup`: the thrower's advancement and the mod trigger.
    fn on_item_pickup(&mut self, mob: EntityKey, item: &ItemEntity);
    /// `ServerLevel.getChunkSource().broadcast(ClientboundTakeItemEntityPacket)` via `Mob.take`, for the dropped item `item_key`.
    fn take(&mut self, collector: u32, item_key: EntityKey, item: &ItemEntity);
    /// `Entity.discard` of the dropped item `key`; mods hear it.
    fn discard_item(&mut self, key: EntityKey);
    /// Mirrors a dropped item's mutated stack into its synced `DATA_ITEM` slot.
    fn sync_item_stack(&mut self, _key: EntityKey) {}
}

#[cfg(test)]
pub(crate) mod test_store {
    use mod_api::{EntityId, EntityTypeKey};
    use sunrise_core::{
        LevelKey,
        geometry::{Aabb, Vec3},
    };
    use sunrise_items::items::ItemStack;
    use sunrise_sim::{
        entities::ItemEntity,
        mobs::Mob,
        store::{
            base::{DEFAULT_MAX_AIR, EntityBase, RemovalReason},
            cold::ColdBase,
            column::SlotColumn,
            entity_store::EntityStore,
            key::EntityKey,
            level_lifetime::{LevelLives, LevelRegistryPin as _},
            occupant::ServerOccupant,
            owner::ServerDirectory,
        },
    };

    /// A level's store with the directory and lifetimes it needs, for tests that spawn into it.
    pub(crate) struct TestStore {
        lives: LevelLives,
        dir: ServerDirectory,
        pub(crate) store: EntityStore<ServerOccupant>,
    }

    impl TestStore {
        pub(crate) fn new() -> Self {
            let mut lives = LevelLives::default();
            let lifetime = lives.open(LevelKey::OVERWORLD);
            Self {
                lives,
                dir: ServerDirectory::default(),
                store: EntityStore::new(lifetime),
            }
        }

        fn spawn(&mut self, id: u32, kind: EntityTypeKey, at: Vec3, bounds: Aabb) -> EntityKey {
            let base = EntityBase::new(
                EntityId::new(id).expect("nonzero entity id"),
                kind,
                [0, 0, 0, id as i32],
                at,
                DEFAULT_MAX_AIR,
            );
            let pin = self.lives.pin(self.store.lifetime()).expect("open level");
            self.store
                .edit_server_direct(&mut self.dir, pin)
                .spawn(base, ColdBase::new(), bounds, false)
                .expect("spawn")
        }

        pub(crate) fn spawn_mob(
            &mut self,
            mobs: &mut SlotColumn<Mob>,
            id: u32,
            mob: Mob,
            at: Vec3,
        ) -> EntityKey {
            let key = self.spawn(id, mob.kind.type_key, at, mob.bounds_at(at));
            mobs.insert(key, mob);
            key
        }

        pub(crate) fn spawn_item(
            &mut self,
            dropped: &mut SlotColumn<ItemEntity>,
            id: u32,
            stack: ItemStack,
            at: Vec3,
        ) -> EntityKey {
            let item = item_entity(stack, at);
            let key = self.spawn(
                id,
                mod_api::__private::entity_types::ITEM,
                at,
                item.bounds_at(at),
            );
            dropped.insert(key, item);
            key
        }

        pub(crate) fn move_to(&mut self, key: EntityKey, to: Vec3) {
            let pin = self.lives.pin(self.store.lifetime()).expect("open level");
            let _ = self
                .store
                .edit_server_direct(&mut self.dir, pin)
                .set_position(ServerOccupant::Entity(key), to);
        }

        pub(crate) fn remove(&mut self, key: EntityKey) {
            let pin = self.lives.pin(self.store.lifetime()).expect("open level");
            self.store
                .edit_server_direct(&mut self.dir, pin)
                .remove(key, RemovalReason::Discarded);
        }
    }

    fn item_entity(stack: ItemStack, at: Vec3) -> ItemEntity {
        ItemEntity {
            attachment_lifetime: Default::default(),
            health: 5,
            synced_fire: false,
            stack,
            thrower: None,
            target: None,
            previous: at,
            ground: sunrise_world::ground_support::GroundState {
                on_ground: true,
                ..Default::default()
            },
            age: 0,
            lifespan: ItemEntity::LIFETIME,
            pickup_delay: 0,
            last_move: None,
            bob_offset: 0.0,
            stack_revision: 0,
            sync_delta: sunrise_sim::store::entity_store::SyncBits::EMPTY,
            stuck: Vec3::ZERO,
            was_touching_water: false,
            no_gravity: false,
            vertical_collision: false,
            size_answer: None,
        }
    }

    #[test]
    fn a_remembered_drop_resolves_its_live_position_until_removal() {
        use sunrise_sim::mobs::item_sensor::DroppedItems;

        let mut fixture = TestStore::new();
        let mut drops = SlotColumn::default();
        let start = Vec3::new(1.5, 64.0, 0.5);
        let end = Vec3::new(4.5, 64.0, 0.5);
        let key = fixture.spawn_item(
            &mut drops,
            1,
            ItemStack::new("minecraft:gold_ingot", 1),
            start,
        );
        let id = EntityId::new(1).unwrap();
        let position = |fixture: &TestStore, drops: &SlotColumn<ItemEntity>| {
            DroppedItems::new(&fixture.store, drops)
                .by_id(id)
                .map(|(_, base)| base.position())
        };

        assert_eq!(position(&fixture, &drops), Some(start));
        fixture.move_to(key, end);
        assert_eq!(position(&fixture, &drops), Some(end));
        fixture.remove(key);
        drops.remove(key);
        fixture.spawn_item(
            &mut drops,
            2,
            ItemStack::new("minecraft:gold_ingot", 2),
            end,
        );
        assert_eq!(position(&fixture, &drops), None);
    }

    #[test]
    #[ignore = "daily"]
    fn nearest_wanted_drop_uses_section_order_and_vertical_range() {
        use crate::game::native_entity_refs::tests::{
            prepare_entity_ticking_neighborhood, with_game_at,
        };
        use sunrise_core::{
            position::ChunkPos,
            prepared_test_support::{SERVER_INPUTS, WORLDGEN_INPUTS},
        };
        use sunrise_sim::mobs::item_sensor::DroppedItems;

        let root = crate::prepared_test_root::prepared_root(&[WORLDGEN_INPUTS, SERVER_INPUTS]);
        with_game_at(root, |game| {
            game.with_turn(|game, lp| {
                prepare_entity_ticking_neighborhood(game, lp, ChunkPos::new(0, 0));
                let kind = game.common.res.mob_types()["minecraft:allay"].clone();
                let mob = Mob::new(kind, 0.0);
                let base = EntityBase::new(
                    EntityId::new(1).unwrap(),
                    mob.kind.type_key,
                    [0; 4],
                    Vec3::new(8.5, 201.0, 8.5),
                    DEFAULT_MAX_AIR,
                );
                let view = crate::game::server_side::ServerAtRef { g: game, lp };
                let w = view.mob_world_base(&[]);
                let mut fixture = TestStore::new();
                let mut drops = SlotColumn::default();
                let stack = || ItemStack::new("minecraft:gold_ingot", 1);
                let above = fixture.spawn_item(&mut drops, 2, stack(), Vec3::new(8.5, 221.0, 8.5));
                let nearest = |fixture: &TestStore, drops: &SlotColumn<ItemEntity>| {
                    DroppedItems::new(&fixture.store, drops).nearest_wanted(
                        &mob,
                        &base,
                        &w,
                        |stack| stack.item.as_ref() == "minecraft:gold_ingot",
                    )
                };
                assert_eq!(nearest(&fixture, &drops), None);
                let first = fixture.spawn_item(&mut drops, 3, stack(), Vec3::new(10.5, 201.0, 8.5));
                fixture.spawn_item(&mut drops, 4, stack(), Vec3::new(6.5, 201.0, 8.5));
                fixture.spawn_item(
                    &mut drops,
                    5,
                    ItemStack::new("minecraft:iron_ingot", 1),
                    base.position(),
                );
                assert_eq!(nearest(&fixture, &drops), EntityId::new(3));
                fixture.remove(first);
                assert_eq!(nearest(&fixture, &drops), EntityId::new(4));
                fixture.move_to(above, Vec3::new(8.5, 202.0, 8.5));
                assert_eq!(nearest(&fixture, &drops), EntityId::new(2));
            });
        });
    }
}
