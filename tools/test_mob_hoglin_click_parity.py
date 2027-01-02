#!/usr/bin/env python3
"""Which clicks keep a hoglin: grown, baby and age-locked hoglins clicked with every item one of them or its class answers, on a hoglin that nothing keeps.

`Hoglin.mobInteract` marks it after any answer that consumes. A name tag, a spawn egg, a lead and shears answer before `mobInteract` is asked.
"""
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import test_command_exec_parity as driver  # noqa: E402

STATES = {"grown": "Age:0", "baby": "Age:-24000", "locked baby": "Age:-24000,AgeLocked:1b", "in love": "Age:0,InLove:300", "resting": "Age:6000"}
ITEMS = """air golden_dandelion crimson_fungus lead shears bucket water_bucket hoglin_spawn_egg name_tag name_tag[custom_name="A"] saddle warped_fungus stick""".split()
KINDS = {"hoglin": ITEMS, "pig": ["golden_dandelion", "carrot"]}
FIELDS = ("PersistenceRequired", "AgeLocked", "Age", "InLove")
UUID = "00000009-0000-0000-0000-%012x"


def run(label, *lines, **more):
    return [{"op": "cmd", "cmd": "/" + line, "label": label, **more} for line in lines]


def quiet(*lines):
    return run("setup", *lines, record=False)


def scene(number, kind, state, item):
    uuid = UUID % number
    summon = "summon %s 7.5 200 7.5 {UUID:[I;9,0,0,%d],NoAI:1b,Silent:1b,PersistenceRequired:0b,IsImmuneToZombification:1b,%s}" % (kind, number, STATES[state])
    ops = quiet("kill @e[type=!player]", "clear @s") + [{"op": "tick", "n": 2}] + quiet(summon, "tp @s 7.5 200 9.5 180 0", f"item replace entity @s weapon.mainhand with {item} 3")
    name = f"{kind}, {state}, {item}"
    # Twice: a golden dandelion locks and unlocks, a lead ties and unties.
    for click in ("first", "second"):
        ops += [{"op": "mob_interact", "uuid": uuid}]
        ops += run(f"{name}, {click} click", *(f"data get entity {uuid} {field}" for field in FIELDS), "data get entity @s SelectedItem.count")
        ops += [{"op": "tick", "n": 45}]
    return name, ops


def groups():
    start = quiet(
        "forceload add 0 0", "gamerule spawn_mobs false", "gamerule advance_time false", "gamerule advance_weather false", "gamerule random_tick_speed 0",
        "difficulty normal", "gamemode survival @s", "fill 1 199 1 14 199 14 stone", "tp @s 7.5 200 9.5")
    cases = [(kind, state, item) for kind, items in KINDS.items() for state in STATES for item in items]
    return [("start", start + [{"op": "wait_chunks", "chunks": [[0, 0]]}, {"op": "settle"}])] + [scene(n, *case) for n, case in enumerate(cases, 1)]


if __name__ == "__main__":
    driver.corpus_module.groups = groups
    raise SystemExit(driver.main())
