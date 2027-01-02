#!/usr/bin/env python3
"""The distance statistics of a player riding each kind of vehicle on a dedicated server, against vanilla's.

A vanilla dedicated server and Sunrise's (`sunrise-client --dedicated --nogui`) each serve a copy of one flat world
vanilla generated first, with Alice an operator. She rides each vehicle in turn (`/ride`) and LocatorBarClient (a
player made of vanilla's protocol code) sends its moves: two in one write, which the server handles in one tick, then
one more a second later. A minecart takes no moves from its rider, so it is given a push instead. The scoreboard then
shows every distance statistic (ServerPlayer.checkRidingStatistics, from rideTick: the distance the seat moved in the
tick, rounded to a centimetre).

Compared exactly: the reply to each `/scoreboard players get`.
"""
import sys

try:
    from . import test_locator_bar_parity as locator
except ImportError:
    import test_locator_bar_parity as locator

NAME = 'riding-statistics-parity'
Y = -60.0
# (statistic, vehicle, its data, what steers it). No mount has AI: it would wander before the player is on it.
RIDES = [
    ('boat', 'oak_boat', 'NoGravity:1b', None),
    ('minecart', 'minecart', '', None),
    ('pig', 'pig', 'NoAI:1b,equipment:{saddle:{id:"saddle",count:1}}', 'carrot_on_a_stick'),
    ('strider', 'strider', 'NoAI:1b,equipment:{saddle:{id:"saddle",count:1}}', 'warped_fungus_on_a_stick'),
    ('horse', 'horse', 'NoAI:1b,Tame:1b,equipment:{saddle:{id:"saddle",count:1}}', None),
    ('happy_ghast', 'happy_ghast', 'NoAI:1b,equipment:{body:{id:"white_harness",count:1}}', None),
    ('nautilus', 'nautilus', 'NoAI:1b,Owner:[I;1,2,3,4],equipment:{saddle:{id:"saddle",count:1}}', None),
]
# From the vehicle's start, in one tick each: uneven steps, so a sum of legs is told from the net move.
MOVES = [[(0.37, 0.0, 0.11), (0.62, 0.0, -0.23)], [(1.05, 0.0, 0.4)]]


def build(command):
    return f'cmd Alice {command}'


def at(z):
    return f'1.0 {Y} {z + 0.5}'


SCRIPT = [('off-setup', [
    'chat on', build('gamerule spawn_monsters false'), build('gamerule spawn_mobs false'),
    build('forceload add -16 -16 16 16'), build(f'tp @s 1.0 {Y} -4.5'),
    *[build(f'scoreboard objectives add {stat} minecraft.custom:minecraft.{stat}_one_cm') for stat, *_ in RIDES],
])]
for stat, kind, data, steer in RIDES:
    vehicle = f'@e[type=minecraft:{kind},limit=1]'
    SCRIPT += [
        # The flat world's own animals load with their chunks, after the setup.
        (f'off-ride-{stat}', [
            build('kill @e[type=!minecraft:player]'),
            build(f'item replace entity @s weapon.mainhand with {steer or "air"}'),
            build(f'summon minecraft:{kind} {at(0)} {{{data}}}'),
            build(f'ride @s mount {vehicle}')]),
    ]
    if stat == 'minecart':
        SCRIPT.append((f'off-move-{stat}', [build(f'data merge entity {vehicle} {{Motion:[0.35d,0.0d,0.1d]}}')]))
    else:
        for i, tick in enumerate(MOVES):
            moves = ';'.join(f'{1.0 + x},{Y + y},{0.5 + z},0,0' for x, y, z in tick)
            SCRIPT.append((f'off-move-{stat}-{i}', [f'vehicle-moves Alice {moves}']))
    SCRIPT += [
        (stat, [build(f'scoreboard players get @s {other}') for other, *_ in RIDES]),
        (f'off-leave-{stat}', [build('ride @s dismount')]),
    ]


def shown(lines):
    steps = {f'step={stat}' for stat, *_ in RIDES}
    return [line for line in lines if len(parts := line.split(' ', 3)) > 3 and parts[1] in steps and parts[2] == 'chat']


def check(vanilla, vanilla_all):
    """Vanilla's run is a proof only if each ride added to its own statistic."""
    for stat, *_ in RIDES:
        if not any(f'step={stat} ' in line and 'commands.scoreboard.players.get.success' in line and f'"{stat}"' in line
                   for line in vanilla):
            return f'riding the {stat} added nothing'
    return None


def main():
    lines = locator.one_player(NAME, SCRIPT, shown, check, 'The distance statistics of a player riding each kind of '
                               'vehicle on a dedicated server.', step_seconds=1.0)
    print(f'riding statistics: {len(lines)} lines identical')


if __name__ == '__main__':
    try:
        main()
    except AssertionError as error:
        sys.exit(f'{NAME}: {error}')
