#!/usr/bin/env python3
"""Mobs that a block or an effect makes are not finalized: no follow range bonus from the spawn.

A blast opens infested stone (its silverfish face south), a bearer of Oozing dies, and bearers of Infested are hurt."""
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import test_command_exec_parity as driver


def quiet(*commands):
    return [{'op': 'cmd', 'cmd': c, 'record': False} for c in commands]


def shown(*commands):
    return [{'op': 'cmd', 'cmd': c} for c in commands]


def tick(n=1):
    return [{'op': 'tick', 'n': n}]


SETUP = quiet(
    '/forceload add 0 0', '/gamerule spawn_mobs false', '/gamerule random_tick_speed 0', '/gamerule advance_time false',
    '/gamerule advance_weather false', '/time set 6000', '/weather clear', '/difficulty normal', '/gamemode creative',
    '/scoreboard objectives add n dummy',
) + [{'op': 'settle', 'required_chunks': [[0, 0]]}] + quiet(
    '/fill 0 199 0 15 199 15 stone', '/fill 0 200 0 15 208 15 air', '/tp @s 14.5 200 14.5 0 0', '/kill @e[type=!player]') + tick(2)

BONUS = 'nbt={attributes:[{modifiers:[{id:"minecraft:random_spawn_bonus"}]}]}'


def counted(kind):
    return shown(f'/execute if entity @e[type={kind},{BONUS}]')


def cleared():
    return quiet('/execute as @e[type=slime] run data merge entity @s {Size:0}', '/kill @e[type=!player]', '/kill @e[type=!player]') + tick(22) + \
        quiet('/kill @e[type=!player]', '/fill 0 199 0 15 199 15 stone', '/fill 0 200 0 15 208 15 air') + tick()


def program():
    ops = quiet('/fill 0 198 0 15 199 15 obsidian', '/fill 7 200 7 8 200 8 infested_stone', '/summon tnt 8.0 201 8.0 {fuse:1}') + tick(1)
    ops += shown('/execute if entity @e[type=silverfish]', '/execute if entity @e[type=silverfish,y_rotation=0]') + counted('silverfish')
    ops += cleared()
    ops += quiet('/summon pig 8.5 200 8.5 {NoAI:1b}', '/effect give @e[type=pig] oozing 60') + tick() + quiet('/kill @e[type=pig]')
    ops += tick() + shown('/execute if entity @e[type=slime]', '/execute if entity @e[type=slime,nbt={Size:1,Health:4f}]') + counted('slime')
    ops += tick(20) + shown('/execute if entity @e[type=slime,nbt={Size:1,Health:4f}]') + counted('slime') + cleared()
    # A tenth of the hits brings silverfish out: with 100 hits, some come on both sides.
    ops += quiet(*[f'/summon pig {x}.5 200 {z}.5 {{NoAI:1b,Health:1000f,attributes:[{{id:"minecraft:max_health",base:1000d}}]}}'
                   for x in range(1, 11, 2) for z in range(1, 11, 2)], '/effect give @e[type=pig] infested 600')
    for _ in range(4):
        ops += tick(11) + quiet('/execute as @e[type=pig] run damage @s 1 minecraft:magic')
    ops += quiet('/execute store result score came n if entity @e[type=silverfish]')
    return ops + shown('/execute if score came n matches 1..') + counted('silverfish') + cleared()


if __name__ == '__main__':
    driver.corpus_module.groups = lambda: [('triggered spawns', SETUP + program())]
    driver.main()
