#!/usr/bin/env python3
"""End gateways in the Overworld: with an exit, without one, and given one later.

`EndGatewayBlock.entityInside` asks for no dimension. A gateway with an exit takes entities anywhere, and one that leads
nowhere outside the End still closes and gives its entity the portal cooldown; only making a new exit is for the End.

One entity of each kind with an item behind it. After every tick `/data get` tells both cooldowns, and `/execute if
entity` whether each went through.
"""
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import test_command_exec_parity as driver

KINDS = {'minecart': '', 'oak_boat': '', 'armor_stand': '', 'arrow': '', 'trident': '', 'ender_pearl': '', 'snowball': '',
         'pig': ',NoAI:1b', 'bat': ',NoAI:1b', 'spider': ',NoAI:1b', 'item': ',Item:{id:"minecraft:coal"}'}
EXIT = 'exit_portal:[I;8,210,8],ExactTeleport:1b'
CASES = ('exit', ',' + EXIT), ('nowhere', ''), ('later', '')
TICKS = 50


def program():
    ops = []

    def cmd(text, label):
        ops.append({'op': 'cmd', 'cmd': text, 'label': label})

    cmd('/gamerule spawn_mobs false', 'no spawns')
    cmd('/forceload add 0 0', 'loaded')
    cmd('/tp @s 28.5 230 8.5', 'out of the way')
    ops.append({'op': 'settle'})
    ops.append({'op': 'tick', 'n': 40})
    for kind, own in KINDS.items():
        for case, exit_portal in CASES:
            name = f'{kind} {case}'
            cmd('/setblock 2 200 2 end_gateway{Age:200L%s}' % exit_portal, name + ': gateway')
            for tag, what in (case + 'a', kind + ' 2.5 200.2 2.5 {%s' + own), (
                    case + 'b', 'item 2.5 200.2 2.5 {%s,Item:{id:"minecraft:stone"}'):
                cmd('/summon ' + what % f'Tags:["{tag}"],NoGravity:1b' + '}', f'{name}: summon {tag}')
            for tick in range(1, TICKS + 1):
                ops.append({'op': 'tick', 'n': 1})
                for tag in case + 'a', case + 'b':
                    cmd(f'/data get entity @e[tag={tag},limit=1] PortalCooldown', f'{name}: {tag} cooldown at {tick}')
                    cmd(f'/execute if entity @e[tag={tag},x=8,y=205,z=8,dx=0,dy=5,dz=0]', f'{name}: {tag} through at {tick}')
                if case == 'later' and tick == 10:
                    cmd('/data merge block 2 200 2 {%s}' % EXIT, name + ': exit')
            for tag in case + 'a', case + 'b':
                cmd(f'/kill @e[tag={tag}]', f'{name}: kill {tag}')
            cmd('/setblock 2 200 2 air', name + ': remove')
            # A killed mob stays for 20 ticks.
            ops.append({'op': 'tick', 'n': 25})
    return ops


def main():
    if '--work-dir' not in sys.argv:
        sys.argv += ['--work-dir', str(driver.lab.LOCAL / 'gateway-overworld')]
    driver.corpus_module.groups = lambda: [('gateway in the overworld', program())]
    return driver.main()


if __name__ == '__main__':
    raise SystemExit(main())
