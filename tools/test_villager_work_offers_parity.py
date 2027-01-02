#!/usr/bin/env python3
"""A villager nobody has traded with makes its trades when it works at its job site, if the work step looks at them.

Each case is a villager in a cell of its own beside its job site, with a trade set of its own set to a known seed. After
long enough for all of them to work, their saved trades, restocks and the next draw of each set's sequence are compared.
"""
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import test_command_exec_parity as driver

USED = ('Offers:{Recipes:[{buy:{id:"minecraft:emerald",count:1},sell:{id:"minecraft:glass",count:1},uses:3,maxUses:9,'
        'rewardExp:0b,xp:1,priceMultiplier:0f,demand:0,specialPrice:0}]}')
# Label, job, its block, level, and what else is saved.
CASES = (
    ('never restocked', 'farmer', 'composter', 1, ''),
    ('never restocked', 'librarian', 'lectern', 1, ''),
    ('level 3', 'armorer', 'blast_furnace', 3, 'Xp:75'),
    ('a day ago', 'mason', 'stonecutter', 1, 'LastRestock:-20000L'),
    ('a day ago, once', 'fletcher', 'fletching_table', 1, 'LastRestock:-20000L,RestocksToday:1'),
    ('a day ago, three times', 'shepherd', 'loom', 1, 'LastRestock:-20000L,RestocksToday:3'),
    ('once, long enough ago', 'butcher', 'smoker', 1, 'LastRestock:-5000L,RestocksToday:1'),
    ('twice today', 'toolsmith', 'smithing_table', 1, 'LastRestock:0L,RestocksToday:2'),
    ('no trades left', 'leatherworker', 'cauldron', 1, 'Offers:{Recipes:[]}'),
    ('used', 'weaponsmith', 'grindstone', 1, USED),
    ('used, a day ago', 'cleric', 'brewing_stand', 1, 'LastRestock:-20000L,' + USED),
)


def program():
    ops = []

    def cmd(text, label, **more):
        ops.append({'op': 'cmd', 'cmd': text, 'label': label, **more})
    for text in ('/gamerule spawn_mobs false', '/gamerule advance_time false', '/time set 3000', '/gamemode creative @s',
                 '/clear @s', '/tp @s 8.5 210 8.5', '/forceload add 0 0 47 15'):
        cmd(text, 'world')
    ops.append({'op': 'tick', 'n': 60})
    cmd('/tick freeze', 'frozen')
    at = [(2 + 4 * (i % 10), 2 + 6 * (i // 10)) for i in range(len(CASES))]
    for (label, job, block, level, saved), (x, z) in zip(CASES, at):
        label = f'{job}, {label}'
        cmd(f'/fill {x - 1} 199 {z - 1} {x + 2} 202 {z + 1} stone', f'{label}: cell')
        cmd(f'/fill {x} 200 {z} {x} 201 {z} air', f'{label}: room')
        cmd(f'/setblock {x + 1} 200 {z} {block}', f'{label}: job site')
        cmd(f'/random reset minecraft:trade_set/{job}/level_{level} 5 false false', f'{label}: seed')
        site = '"minecraft:job_site":{value:{pos:[I;%d,200,%d],dimension:"minecraft:overworld"}}' % (x + 1, z)
        cmd('/summon villager %d.5 200 %d.5 {Tags:["%s"],Silent:1b,PersistenceRequired:1b,VillagerData:{profession:"%s",level:%d,'
            'type:"plains"},attributes:[{id:"minecraft:follow_range",base:0.5}],Brain:{memories:{%s}}%s}'
            % (x, z, job, job, level, site, ',' + saved if saved else ''), f'{label}: villager')
        cmd(f'/data get entity @e[tag={job},limit=1] Offers', f'{label}: trades before')
    cmd('/tick unfreeze', 'run')
    ops.append({'op': 'tick', 'n': 1500})
    cmd('/tick freeze', 'frozen')
    cmd('/time query gametime', 'game time', record=False, trace=True)
    for label, job, _, level, _ in CASES:
        label = f'{job}, {label}'
        # Every one of them has worked.
        cmd(f'/execute if data entity @e[tag={job},limit=1] Brain.memories."minecraft:last_worked_at_poi"', f'{label}: worked')
        cmd(f'/data get entity @e[tag={job},limit=1] Offers', f'{label}: trades')
        cmd(f'/data get entity @e[tag={job},limit=1] RestocksToday', f'{label}: restocks')
        cmd(f'/random value 0..1000000000 minecraft:trade_set/{job}/level_{level}', f'{label}: next draw')
        # When it worked is chance.
        cmd(f'/data get entity @e[tag={job},limit=1] LastRestock', f'{label}: last restock', record=False, trace=True)
    cmd('/kill @e[type=villager]', 'end')
    return ops


def main():
    if '--work-dir' not in sys.argv:
        sys.argv += ['--work-dir', str(driver.lab.LOCAL / 'villager-work-offers')]
    driver.corpus_module.groups = lambda: [('work offers', program())]
    return driver.main()


if __name__ == '__main__':
    raise SystemExit(main())
