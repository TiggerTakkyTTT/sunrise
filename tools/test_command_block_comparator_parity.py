#!/usr/bin/env python3
"""What a command that writes a block's data tells the comparators beside it, in vanilla and in Sunrise.

Each block a comparator can read is filled, then its data is written with a comparator beside it, one behind a solid block
and one in front of another side. Their outputs are read on every tick after the command.
"""
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import test_command_exec_parity as driver

ITEMS = 'Items:[{Slot:0b,id:"stone",count:64},{Slot:1b,id:"stone",count:64},{Slot:2b,id:"stone",count:64}]'
EMPTY = ['remove {at} Items', 'merge {at} {{Items:[]}}', 'modify {at} Items set value []', 'modify {at} Items[0].count set value 1',
         'modify {at} Items append value {{Slot:4b,id:"dirt",count:64}}', 'merge {at} {{CustomName:"a"}}']
DISC = '{id:"music_disc_cat"}'
BOOK = '{id:"written_book",components:{written_book_content:{title:"a",author:"b",pages:["1","2","3","4"]}}}'
BLOCKS = [
    *((block, ITEMS, EMPTY) for block in (
        'chest', 'trapped_chest', 'copper_chest', 'barrel', 'dispenser', 'dropper', 'hopper[enabled=false]', 'shulker_box', 'red_shulker_box',
        'furnace', 'smoker', 'blast_furnace', 'brewing_stand', 'crafter')),
    ('crafter', 'disabled_slots:[I;1,2,3]', ['remove {at} disabled_slots', 'merge {at} {{disabled_slots:[I;0,1,2,3,4,5]}}']),
    ('jukebox[has_record=true]', f'RecordItem:{DISC}', ['remove {at} RecordItem', 'modify {at} RecordItem set value {{id:"music_disc_13"}}',
                                                        'modify {at} RecordItem.id set value "stone"', 'merge {at} {{ticks_since_song_started:99999L}}']),
    ('jukebox', '', ['modify {at} RecordItem set value {{id:"music_disc_13"}}']),
    ('lectern[has_book=true]', f'Book:{BOOK},Page:3', ['remove {at} Book', 'remove {at} Page', 'merge {at} {{Page:1}}', 'modify {at} Page set value 2']),
    ('chiseled_bookshelf[slot_0_occupied=true,slot_2_occupied=true]', 'Items:[{Slot:0b,id:"book"},{Slot:2b,id:"book"}],last_interacted_slot:2',
     ['remove {at} Items', 'merge {at} {{last_interacted_slot:0}}', 'remove {at} last_interacted_slot', 'merge {at} {{last_interacted_slot:-1}}']),
    ('decorated_pot', 'item:{id:"stone",count:64}', ['remove {at} item', 'modify {at} item.count set value 1', 'merge {at} {{item:{{id:"dirt",count:3}}}}',
                                                     'merge {at} {{sherds:{{front:"angler_pottery_sherd"}}}}']),
    ('decorated_pot', '', ['merge {at} {{item:{{id:"dirt",count:32}}}}']),
    ('oak_shelf', 'Items:[{Slot:0b,id:"stone"},{Slot:2b,id:"stone"}]', ['remove {at} Items', 'merge {at} {{Items:[{{Slot:1b,id:"stone"}}]}}', 'remove {at} Items[0]']),
    ('command_block', 'SuccessCount:5', ['remove {at} SuccessCount', 'merge {at} {{SuccessCount:9}}', 'modify {at} SuccessCount set value 12']),
    ('sculk_sensor', 'last_vibration_frequency:4', ['remove {at} last_vibration_frequency', 'merge {at} {{last_vibration_frequency:9}}']),
    ('sculk_sensor[sculk_sensor_phase=active,power=3]', 'last_vibration_frequency:4', ['remove {at} last_vibration_frequency', 'merge {at} {{last_vibration_frequency:9}}']),
    ('calibrated_sculk_sensor[sculk_sensor_phase=active,power=3]', 'last_vibration_frequency:4', ['merge {at} {{last_vibration_frequency:9}}']),
    ('bee_nest[honey_level=3]', '', ['merge {at} {{bees:[{{entity_data:{{id:"bee"}},ticks_in_hive:1,min_ticks_in_hive:900}}]}}']),
    ('creaking_heart[creaking_heart_state=awake]', '', ['merge {at} {{creaking:[I;1,2,3,4]}}']),
    ('copper_golem_statue[copper_golem_pose=star]', '', ['merge {at} {{CustomName:"a"}}']),
    ('comparator[facing=north]', 'OutputSignal:7', ['merge {at} {{OutputSignal:3}}']),
    ('oak_sign', '', ['merge {at} {{is_waxed:1b}}']), ('beacon', '', ['merge {at} {{CustomName:"a"}}']), ('ender_chest', '', ['merge {at} {{components:{{rarity:"epic"}}}}']),
    ('test_block[mode=log]', '', ['merge {at} {{message:"a"}}']), ('potent_sulfur', '', ['merge {at} {{countdown:4}}']),
]
# Writers that are not /data.
OTHERS = ['/item replace block 4 200 4 container.0 with air', '/setblock 4 200 4 {bare}{{{none}}}', '/setblock 4 200 4 {block}{{{none}}} strict',
          '/fill 4 200 4 4 200 4 {bare}{{{none}}}', '/fill 4 200 4 4 200 4 {block}{{{none}}} strict', '/execute store result {at} {path} int 1 run data get entity @s Pos[1] 0.05',
          '/loot replace {at} container.0 loot blocks/stone', '/loot insert 4 200 4 loot blocks/stone']
EDITED = {'chest': ('Items:[]', 'Items[0].count'), 'jukebox[has_record=true]': ('', 'ticks_since_song_started'),
          'lectern[has_book=true]': (f'Book:{BOOK}', 'Page'), 'decorated_pot': ('', 'item.count'), 'barrel': ('Items:[]', 'Items[0].count'),
          'command_block': ('SuccessCount:1', 'SuccessCount'), 'oak_shelf': ('Items:[]', 'Items[0].count')}
AT = 'block 4 200 4'
# Beside the block, beside it with another side to it, and behind a solid block.
COMPARATORS = {(5, 200, 4): 'west', (4, 200, 5): 'east', (2, 200, 4): 'east', (4, 200, 2): 'south'}


def commands(label, *lines):
    return [{'op': 'cmd', 'cmd': line, 'label': label} for line in lines]


def read(label):
    return commands(label, *(f'/data get block {x} {y} {z} OutputSignal' for x, y, z in COMPARATORS))


def play(block, data, line):
    name = f'{block}{{{data}}}'
    label = f'{name}: {line}'
    ops = commands(label, '/setblock 3 200 4 stone', '/setblock 4 200 3 glass', f'/setblock 4 200 4 {name}',
                   *(f'/setblock {x} {y} {z} comparator[facing={facing}]' for (x, y, z), facing in COMPARATORS.items()))
    ops += [{'op': 'tick', 'n': 4}, *read(label), *commands(label, line)]
    for _ in range(4):
        ops += [{'op': 'tick', 'n': 1}, *read(label)]
    # What it says a second time, when nothing changes.
    ops += [*commands(label, line), {'op': 'tick', 'n': 3}, *read(label)]
    return ops + commands(label, *(f'/setblock {x} {y} {z} air' for x, y, z in (*COMPARATORS, (4, 200, 4), (3, 200, 4), (4, 200, 3))), '/kill @e[type=item,distance=..20]')


def cases():
    ops = []
    for block, data, lines in BLOCKS:
        for line in lines:
            ops += play(block, data, '/data ' + line.format(at=AT))
    return ops


def others():
    ops = []
    fills = {}
    for block, data, _ in BLOCKS:
        fills.setdefault(block, data)
    for block, (none, path) in EDITED.items():
        for line in OTHERS:
            ops += play(block, fills[block], line.format(at=AT, block=block, bare=block, none=none, path=path))
    return ops


def double():
    """The other half of a double chest hears nothing of its own."""
    ops = []
    for half in ('4 200 4', '4 200 5'):
        for line in ('/data remove block {} Items', '/data merge block {} {{Items:[{{Slot:3b,id:"stone",count:64}}]}}'):
            line = line.format(half)
            ops += commands(line, '/setblock 4 200 4 chest[facing=west,type=right]{Items:[{Slot:0b,id:"stone",count:64}]}',
                            '/setblock 4 200 5 chest[facing=west,type=left]{Items:[{Slot:0b,id:"stone",count:64}]}',
                            '/setblock 5 200 4 comparator[facing=west]', '/setblock 5 200 5 comparator[facing=west]')
            for given in ([], commands(line, line)):
                ops += [*given, {'op': 'tick', 'n': 4}, *commands(line, '/data get block 5 200 4 OutputSignal', '/data get block 5 200 5 OutputSignal')]
            ops += commands(line, *(f'/setblock {at} air' for at in ('5 200 4', '5 200 5', '4 200 4', '4 200 5')), '/kill @e[type=item,distance=..20]')
    return ops


def groups():
    setup = commands('setup', '/forceload add 0 0', '/gamemode creative @s', '/fill 0 199 0 15 199 15 stone', '/tp @s 8.5 200 8.5')
    setup += [{'op': 'wait_chunks', 'chunks': [[0, 0]]}, {'op': 'settle'}, {'op': 'tick', 'n': 40}, {'op': 'settle'}]
    return [('block comparator setup', setup), ('block comparator', cases()), ('block comparator others', others()), ('block comparator double', double())]


driver.corpus_module.groups = groups
if __name__ == '__main__':
    driver.main()
