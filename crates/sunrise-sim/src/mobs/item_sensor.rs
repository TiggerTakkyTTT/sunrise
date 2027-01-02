//! The dropped entities a mob can sense during its turn.
use super::{Mob, MobWorld};
use crate::entities::ItemEntity;
use crate::items::ItemStack;
use crate::store::{
    base::EntityBase,
    column::SlotColumn,
    entity_store::{EntityStore, RememberedPosition},
    family::Family,
    key::EntityKey,
    occupant::ServerOccupant,
    query::{FamilyTest, QueryControl, QueryHit, QueryRoute},
};
use mod_api::EntityId;
use sunrise_core::geometry::{Aabb, Vec3};

/// An item identity retained by a brain or position tracker.
#[derive(Clone, Debug, PartialEq)]
pub struct RememberedDrop(RememberedPosition);

impl RememberedDrop {
    pub fn id(&self) -> EntityId {
        self.0.id
    }

    pub fn position(&self, items: Option<DroppedItems<'_>>) -> Vec3 {
        self.0.position(items.map(|items| items.store))
    }
}

/// Dropped entities and their current positions in one server level.
pub struct DroppedItems<'a> {
    store: &'a EntityStore<ServerOccupant>,
    items: &'a SlotColumn<ItemEntity>,
}

impl<'a> DroppedItems<'a> {
    pub fn new(store: &'a EntityStore<ServerOccupant>, items: &'a SlotColumn<ItemEntity>) -> Self {
        Self { store, items }
    }

    pub fn remember(&self, id: EntityId) -> Option<RememberedDrop> {
        let key = self.store.by_id(id)?.entity_key()?;
        self.get(key)?;
        self.store.remember_position(key).map(RememberedDrop)
    }

    /// Resolve a live drop by its generational key.
    pub fn get(&self, key: EntityKey) -> Option<(&'a ItemEntity, &'a EntityBase)> {
        let item = self.items.get(key)?;
        let base = self.store.base(key).filter(|base| !base.is_removed())?;
        Some((item, base))
    }

    /// Follow a remembered entity ID through the live level, without keeping a
    /// storage key across mob turns.
    pub fn by_id(&self, id: EntityId) -> Option<(&'a ItemEntity, &'a EntityBase)> {
        self.get(self.store.by_id(id)?.entity_key()?)
    }

    /// `Level.getEntitiesOfClass(ItemEntity.class, area)`, in section order.
    pub fn in_box(&self, area: Aabb) -> Vec<EntityKey> {
        let mut keys = Vec::new();
        self.visit_in_box(area, |key, _, _| keys.push(key));
        keys
    }

    fn visit_in_box(
        &self,
        area: Aabb,
        mut visit: impl FnMut(EntityKey, &'a ItemEntity, &'a EntityBase),
    ) {
        self.store.visit(
            area,
            QueryRoute::Typed {
                test: &FamilyTest(Family::Item),
                max: 0,
            },
            |hit| {
                if let QueryHit::Occupant(ServerOccupant::Entity(key)) = hit
                    && let Some((item, base)) = self.get(key)
                    && item.bounds_at(base.position()).intersects(area)
                {
                    visit(key, item, base);
                }
                QueryControl::Continue
            },
        );
    }

    /// `NearestItemSensor.doTick`: sort by distance, keeping the level's
    /// order on ties, then ask the mob's pickup rule and its line of sight.
    pub fn nearest_wanted(
        &self,
        mob: &Mob,
        base: &EntityBase,
        world: &MobWorld<'_>,
        mut wants: impl FnMut(&ItemStack) -> bool,
    ) -> Option<EntityId> {
        let at = base.position();
        let bounds = mob.bounds(base).inflate(Vec3::new(32.0, 16.0, 32.0));
        let mut nearby = Vec::new();
        self.visit_in_box(bounds, |_, item, base| {
            let position = base.position();
            let distance = position.distance_squared(at);
            nearby.push((distance, base.id, position, &item.stack));
        });
        nearby.sort_by(|a, b| a.0.total_cmp(&b.0));
        let eye = Vec3::new(at.x, mob.eye_y(base), at.z);
        nearby.into_iter().find_map(|(distance, id, pos, stack)| {
            let item_eye = Vec3::new(pos.x, pos.y + ItemEntity::EYE_HEIGHT, pos.z);
            (wants(stack) && distance < 32.0 * 32.0 && world.line_of_sight(eye, item_eye))
                .then_some(id)
        })
    }
}
