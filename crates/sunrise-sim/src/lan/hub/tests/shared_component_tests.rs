use super::*;
use crate::items::ItemStack;
use crate::lan::menu::Slots;
use mod_api::testing::{FakeHost, with_shared_components};
use sunrise_core::nbt::Tag;
use sunrise_protocol::registry::Ids;

const CHARGE: &str = "test:charge";
const PLAIN: &str = "test:plain";

struct Charge;
impl mod_api::Component for Charge {
    type Value = i32;
    fn id(&self) -> &str {
        CHARGE
    }
    fn decode(&self, value: &Tag) -> Option<i32> {
        match value {
            Tag::Int(value) => Some(*value),
            _ => None,
        }
    }
    fn encode(&self, value: i32) -> Tag {
        Tag::Int(value)
    }
}

fn stack() -> ItemStack {
    let mut stack = ItemStack::new("minecraft:stone", 1);
    set(&mut stack, CHARGE, 1);
    set(&mut stack, PLAIN, 1);
    stack
}

fn set(stack: &mut ItemStack, id: &str, value: i32) {
    stack.data_mut().set_other(id, Some(Tag::Int(value)));
}

fn set_in_place(stack: &ItemStack, value: i32) {
    let shared = stack.data().unwrap().shared().get(CHARGE).unwrap();
    shared
        .mutate(&mut FakeHost::new(), &Charge, |charge| *charge = value)
        .unwrap();
}

/// The (window, slot) of every slot update queued for the guest.
fn slots(rx: &std::sync::mpsc::Receiver<crate::lan::Out>) -> Vec<(i32, i16)> {
    queued_play_packets(rx)
        .filter_map(|packet| match packet {
            C::ContainerSetSlot(set) => Some((set.container, set.slot)),
            _ => None,
        })
        .collect()
}

/// `RemoteSlot.Synchronized` holds a copy that shares its component values, so a value changed in
/// place is no difference to it, in the inventory menu and in an open one.
#[test]
fn a_shared_value_changed_in_place_sends_no_slot_but_one_set_anew_does() {
    const MENU: &str = "test:charger";
    with_shared_components(&[CHARGE], || {
        let mut sync = SyncData::empty();
        sync.builtin
            .registries
            .insert("minecraft:menu".into(), Ids::from_names(vec![MENU.into()]));
        let (mut hub, rx, mut slab) = hub_with_sync(sync);
        let level = overworld(&hub);
        let world = World::new(sunrise_world::registry::BlockStateId(0), 0);
        let (conn, key) = (hub.guests[0].conn, hub.guests[0].player);
        slab.record_mut(key).unwrap().inventory[9] = Some(stack());
        hub.sync_player_state(0, &mut slab);
        assert_eq!(slots(&rx), [(0, 9)], "the stack itself is news");

        let window = hub
            .open_menu_window_at(
                conn,
                MENU,
                Tag::String("Test".into()),
                None,
                Slots::Native,
                vec![None; 2],
                None,
                Some(menu_type(MENU)),
                None,
                &mut slab,
            )
            .unwrap();
        // The open menu's first player slot, after its own two.
        const OPEN_SLOT: i16 = 2;
        let sent = |hub: &mut Hub, slab: &mut crate::lan::TestSlab| {
            hub.sync_player_state(0, slab);
            hub.sync_containers(level, &world, slab);
            slots(&rx)
        };
        assert_eq!(sent(&mut hub, &mut slab), [], "unchanged");

        set_in_place(slab.record(key).unwrap().inventory[9].as_ref().unwrap(), 2);
        assert_eq!(sent(&mut hub, &mut slab), [], "changed in place");

        let both = [(0, 9), (window as i32, OPEN_SLOT)];
        for (id, value) in [(CHARGE, 3), (PLAIN, 2)] {
            let record = slab.record_mut(key).unwrap();
            set(record.inventory[9].as_mut().unwrap(), id, value);
            assert_eq!(sent(&mut hub, &mut slab), both, "{id} set anew");
        }
    });
}

/// `Slot.setByPlayer` stores the stack it is given, so a number key that swaps two equal stacks
/// swaps their shared values too.
#[test]
fn a_menu_writes_back_the_shared_value_of_an_equal_stack() {
    use crate::{containers::BlockEntity, lan::menu::write_links};
    const AT: (i32, i32, i32) = (1, 64, 1);
    with_shared_components(&[CHARGE], || {
        let mut world = World::new(sunrise_world::registry::BlockStateId(0), 0);
        let mut slots = vec![None; 27];
        slots[0] = Some(stack());
        world
            .block_entities
            .insert(AT, BlockEntity::Chest(slots.into()));
        let swapped = stack();
        let mut write = || write_links(&mut world, &[AT], vec![Some(swapped.clone())]);
        assert_eq!(write(), [AT], "equal, with a value of its own");
        assert_eq!(write(), [], "the slot holds that very value");
        set_in_place(&swapped, 7);
        let held = world.block_entities.get(&AT).unwrap().slots()[0].as_ref();
        let value = held.unwrap().data().unwrap().value(CHARGE).unwrap();
        assert_eq!(*value, Tag::Int(7));
    });
}

fn menu_type(id: &'static str) -> &'static crate::containers::ModMenuType {
    Box::leak(Box::new(crate::containers::ModMenuType {
        id,
        owner: "test",
        slots: 2,
        player_inventory: true,
        player_equipment: false,
        data_slots: 0,
        owned_slots: None,
        results: Vec::new(),
        inputs: Vec::new(),
        crafting: None,
        links: None,
    }))
}
