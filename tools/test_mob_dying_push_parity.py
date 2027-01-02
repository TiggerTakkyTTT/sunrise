#!/usr/bin/env python3
"""What a dying mob still pushes, and what still pushes it: the horse family and parrots until the body is gone.

Every mob is `NoAI`, so a push shows in `Motion` alone and no draw takes part. A parrot in a vine is pushed too."""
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

KINDS = ('horse', 'donkey', 'mule', 'llama', 'trader_llama', 'camel', 'skeleton_horse', 'zombie_horse', 'parrot', 'pig', 'cow', 'bat')


def motion(*tags):
    return shown(*[f'/data get entity @e[tag={tag},limit=1] Motion' for tag in tags])


def pair(kind):
    nbt = 'NoAI:1b,NoGravity:1b,Silent:1b,PersistenceRequired:1b'
    return quiet(f'/summon {kind} 8.5 200 8.5 {{{nbt},Age:0,Tags:["one"]}}',
                 f'/summon husk 8.8 200 8.6 {{{nbt},IsBaby:0b,Tags:["two"]}}')


def program():
    ops = []
    for kind in KINDS:
        ops += pair(kind) + quiet('/damage @e[tag=one,limit=1] 1000 minecraft:magic')
        for _ in range(3):
            ops += tick() + motion('one', 'two')
        ops += tick(12) + motion('one', 'two') + tick(8) + motion('two') + quiet('/kill @e[type=!player]') + tick(22)
        ops += quiet('/kill @e[type=!player]') + tick()
    for kind in ('horse', 'parrot', 'pig'):
        ops += quiet('/setblock 8 199 7 stone', '/fill 8 200 7 8 201 7 stone', '/fill 8 200 8 8 201 8 vine[north=true]')
        ops += pair(kind)
        for _ in range(3):
            ops += tick() + motion('one', 'two')
        ops += quiet('/kill @e[type=!player]', '/fill 8 200 7 8 201 8 air') + tick(22) + quiet('/kill @e[type=!player]') + tick()
    return ops


if __name__ == '__main__':
    driver.corpus_module.groups = lambda: [('dying mobs push', SETUP + program())]
    driver.main()
