#!/usr/bin/env python3
"""Compare whole generated chunks block-for-block with vanilla.

Vanilla side: VanillaChunkGenerationOracle drives the actual ChunkGenerator
stages (structure starts and references, biomes, terrain with surface and
carvers, then biome decoration with every placed feature and structure piece)
through real WorldGenRegion instances. Sunrise side: the chunk_dump probe
runs the same stages in the same order. Every block state, quart biome and
block entity (canonical NBT) of each target chunk is compared.

Cases: terrain sites for several seeds across the overworld, the Nether and the
End, plus rectangles around vanilla structure starts found by scanning each
seed (villages, mineshafts, strongholds, ancient cities, trial chambers,
monuments, mansions, ...), and the fixed sites of REGRESSIONS.

usage: test_chunk_generation_parity.py [--seeds N] [--per-structure K]
       [--filter REGEX] [--dimension overworld|the_nether|the_end] [--keep]
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
import random
import re
import subprocess
import sys
import time
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import lab, test_rust_parity as base

SEEDS = [12345, -7046029254386353131, 987654321987, 4242, -1, 0x5DEECE66D, 20260607, 777]
# Sites from bug reports, compared on every run: seed, dimension, chunk
# rectangle x0,z0,x1,z1 and label.
REGRESSIONS = [
    (-1860902098141295193, 'the_nether', '-1,6,3,9', 'bastion_remnant across 20 chunks (#249)'),
]
# A known 26.4 multi-noise site with an Ice Caves quart sample.
ICE_CAVES_SAMPLE = (-122182, -18, -23374)
# A natural Ice Caves chunk with representative underground feature blocks.
ICE_CAVES_FEATURE_CHUNK = (0, -7633, -1460)
ICE_CAVES_FEATURE_COUNTS = {
    'minecraft:ice_crystal': 1,
    'minecraft:icicle': 2,
    'minecraft:brittle_ice': 12,
    'minecraft:glow_lichen': 0,
}
# A nearby natural Ice Caves chunk with packed-ice output from `large_icicle`.
ICE_CAVES_LARGE_FEATURE_CHUNK = (0, -7632, -1462)
# Candidate from the natural seed-0 feature chunk; its saved vanilla and Sunrise
# block/biome snapshots both show Ice Caves, two air blocks, and packed ice below.
ICE_CAVES_SPAWN_SITE = (0, -122124, -2, -23349)
ICE_CAVES_STAGE_NAMES = ('noise', 'surface', 'carvers')
RESOURCES = lab.RESOURCES
ORACLE = lab.ROOT / 'mods/sunrise/src/test/java/dev/sunriselab/parity/VanillaChunkGenerationOracle.java'


def fixtures_for_mode(ice_caves=False):
    """Select natural Ice Caves biome-sample and feature-witness chunks."""
    if not ice_caves:
        return []
    x, y, z = ICE_CAVES_SAMPLE
    chunk_x, chunk_z = x >> 4, z >> 4
    sample_rect = f'{chunk_x},{chunk_z},{chunk_x},{chunk_z}'
    seed, feature_x, feature_z = ICE_CAVES_FEATURE_CHUNK
    feature_rect = f'{feature_x},{feature_z},{feature_x},{feature_z}'
    large_seed, large_x, large_z = ICE_CAVES_LARGE_FEATURE_CHUNK
    large_rect = f'{large_x},{large_z},{large_x},{large_z}'
    return [
        (0, 'overworld', sample_rect, f'natural Ice Caves quart sample at {x},{y},{z}'),
        (seed, 'overworld', feature_rect, f'natural Ice Caves feature witness at {feature_x},{feature_z}'),
        (large_seed, 'overworld', large_rect, f'natural Ice Caves large icicle witness at {large_x},{large_z}'),
    ]


def stage_fixtures_for_mode():
    """Pair each pre-decoration stage with the fixed natural Ice Caves witnesses."""
    return [(stage, fixture) for stage in ICE_CAVES_STAGE_NAMES for fixture in fixtures_for_mode(ice_caves=True)]


def build_dir():
    path = lab.LOCAL / 'chunk-generation-parity'
    path.mkdir(parents=True, exist_ok=True)
    return path


class Oracle:
    def __init__(self):
        self.lock, self.jars, self.libraries = base.verify_artifacts()
        self.dependencies = os.pathsep.join(map(str, [self.jars['server'], *self.libraries]))
        self.classes = build_dir() / 'classes'
        self.classes.mkdir(exist_ok=True)
        result = subprocess.run(['javac', '--release', str(self.lock['minecraft']['java_major']), '-proc:none', '-cp', self.dependencies,
                                 '-d', str(self.classes), str(ORACLE)], capture_output=True, text=True)
        if result.returncode:
            raise SystemExit('javac failed:\n' + result.stderr[-4000:])

    def run(self, out, args):
        result = subprocess.run(['java', '-Xmx8G', '-cp', str(self.classes) + os.pathsep + self.dependencies,
                                 'dev.sunriselab.parity.VanillaChunkGenerationOracle', *map(str, [args[0], out, *args[1:]])],
                                capture_output=True, text=True, env=dict(os.environ))
        if result.returncode:
            output = (result.stdout + result.stderr).splitlines()
            lines = [l for l in output if 'Exception' in l or 'Caused' in l or '\tat ' in l]
            # A JVM that dies without an exception (killed for memory, no heap to reserve) has none of those lines:
            # say how it ended and show its last output, or the failure reads as an empty message.
            how = f'exit {result.returncode}' + (' (killed by signal %d)' % -result.returncode if result.returncode < 0 else '')
            raise SystemExit(f'oracle failed ({how}): ' + ' | '.join(lines[:10] or output[-10:]))
        return result.stdout + result.stderr

    def run_lighting(self, out, block_dump, seed, dimension, min_y, max_y):
        self.run(out, ['light', seed, dimension, block_dump, min_y, max_y])


def rust_binary(test_support=False):
    command = ['cargo', 'build', '--profile', 'fast', '-q', '-p', 'sunrise-world', '--example', 'world_probe']
    if test_support:
        command += ['--features', 'test-support']
    subprocess.run(command, check=True, cwd=lab.ROOT)
    metadata = json.loads(subprocess.check_output(['cargo', 'metadata', '--no-deps', '--format-version', '1'], cwd=lab.ROOT, text=True))
    return Path(metadata['target_directory']) / 'fast/examples/world_probe'


def run_rust(binary, out, seed, dimension, rects, scan=False):
    env = dict(os.environ)
    if scan:
        env['SUNRISE_SCAN'] = '1'
    with open(out, 'w') as handle:
        result = subprocess.run([str(binary), 'chunk_dump', str(RESOURCES), str(seed), dimension, *rects], stdout=handle, stderr=subprocess.PIPE, text=True, env=env, cwd=lab.ROOT)
    if result.returncode:
        raise SystemExit('chunk_dump failed: ' + result.stderr[-2000:])
    return result.stderr


def parse_dump(lines):
    chunks, current = {}, None
    for line in lines:
        if line.startswith('chunk '):
            _, x, z = line.split()
            current = (int(x), int(z))
            chunks[current] = {'q': {}, 'y': {}, 'o': {}, 'be': {}, 't': [], 'p': []}
        elif line.startswith('q '):
            _, q, row = line.split(' ', 2)
            chunks[current]['q'][int(q)] = row
        elif line.startswith('y '):
            _, y, row = line.split(' ', 2)
            chunks[current]['y'][int(y)] = row
        elif line.startswith('o '):
            _, y, row = line.split(' ', 2)
            if len(row) != 64 or any(ch not in '0123456789abcdef' for ch in row):
                raise ValueError(f'invalid noise solid occupancy row at y={y}: expected 64 lowercase hex digits')
            chunks[current]['o'][int(y)] = row
        elif line.startswith('t '):
            chunks[current]['t'].append(line[2:])
        elif line.startswith('p '):
            chunks[current]['p'].append(line[2:])
        elif line.startswith('be '):
            head, *forms = line.split('\t')
            parts = head.split(' ')
            chunks[current]['be'][(int(parts[1]), int(parts[2]), int(parts[3]))] = forms
    return chunks


def parse_light_dump(lines, min_y, max_y):
    """Parse vanilla's explicit sky/block light snapshot, rejecting absent cells."""
    chunks, current = {}, None
    for line in lines:
        if line.startswith('chunk '):
            _, x, z = line.split()
            current = (int(x), int(z))
            if current in chunks:
                raise ValueError(f'duplicate light chunk {current}')
            chunks[current] = {}
        elif line.startswith('l '):
            if current is None:
                raise ValueError('light row before chunk header')
            _, y, sky, block = line.split()
            y = int(y)
            if y in chunks[current]:
                raise ValueError(f'duplicate light row at y={y} in {current}')
            if len(sky) != 256 or any(ch not in '0123456789abcdef' for ch in sky):
                raise ValueError(f'invalid sky light row at y={y}: expected 256 lowercase hex digits')
            if len(block) != 256 or any(ch not in '0123456789abcdef' for ch in block):
                raise ValueError(f'invalid block light row at y={y}: expected 256 lowercase hex digits')
            chunks[current][y] = (sky, block)
    if not chunks:
        raise ValueError('empty light dump')
    expected = set(range(min_y, max_y + 1))
    for pos, rows in chunks.items():
        if set(rows) != expected:
            missing = sorted(expected - set(rows))
            extra = sorted(set(rows) - expected)
            raise ValueError(f'incomplete light rows for chunk {pos}: missing {missing[:3]}, extra {extra[:3]}')
    return chunks


def parse_light(path, min_y, max_y):
    return parse_light_dump(Path(path).read_text().splitlines(), min_y, max_y)


def compare_light_dumps(vanilla, rust):
    """Compare explicit vanilla-relit snapshots; missing chunk/row data is an error."""
    if set(vanilla) != set(rust):
        raise ValueError(f'light chunk sets differ: vanilla {sorted(vanilla)}, Sunrise {sorted(rust)}')
    differences = []
    for pos in sorted(vanilla):
        if set(vanilla[pos]) != set(rust[pos]):
            raise ValueError(f'light Y rows differ for chunk {pos}')
        differences.extend((pos, y, vanilla[pos][y], rust[pos][y])
                           for y in sorted(vanilla[pos]) if vanilla[pos][y] != rust[pos][y])
    return differences


def parse(path):
    return parse_dump(Path(path).read_text().splitlines())


def parse_nbt(text, i=0):
    """Canonical NBT text -> Python values (typed scalars as (type, text) tuples)."""
    c = text[i]
    if c == '{':
        i += 1
        value = {}
        while text[i] != '}':
            j = text.index('=', i)
            key = text[i:j]
            value[key], i = parse_nbt(text, j + 1)
            i += 1  # comma
        return value, i + 1
    if c == '[':
        i += 1
        items = []
        while text[i] != ']':
            item, i = parse_nbt(text, i)
            items.append(item)
            i += 1
        return items, i + 1
    if c == '"':
        i += 1
        out = []
        while text[i] != '"':
            if text[i] == '\\':
                i += 1
            out.append(text[i])
            i += 1
        return ('str', ''.join(out)), i + 1
    if c in 'BIL' and text[i + 1] == '[':
        j = text.index(']', i)
        return (c, text[i + 2:j]), j + 1
    j = i + 1
    while j < len(text) and text[j] not in ',}]':
        j += 1
    return (c, text[i + 1:j]), j


def nbt_matches(vanilla, rust, default):
    """Sunrise stores the placed data only; vanilla saves defaults too. Every key
    Sunrise sets must match, and every other vanilla key must be what vanilla
    loads for an absent key (the oracle's second form)."""
    if isinstance(vanilla, dict) and isinstance(rust, dict):
        default = default if isinstance(default, dict) else {}
        if 'LootTableSeed' in rust and 'LootTable' not in rust:
            rust = {k: v for k, v in rust.items() if k != 'LootTableSeed'}  # vanilla saves the seed only with a table
        for key, value in vanilla.items():
            if key in ('x', 'y', 'z') or (key == 'components' and value == {}):
                continue
            if key in rust:
                if not nbt_matches(value, rust[key], default.get(key)):
                    return False
            elif value != default.get(key):
                return False
        return all(key in vanilla or key in ('x', 'y', 'z') or nbt_matches(default.get(key), rust[key], None) or (key, rust[key]) == VAULT_REWARD
                   or omitted_on_save(key, rust) for key in rust)
    if isinstance(vanilla, tuple) and vanilla[0] == 'str' and isinstance(rust, dict) and set(rust) == {'text'}:
        # A literal text component saves as its plain string: {text:"a"} is "a".
        return vanilla == rust['text']
    if isinstance(vanilla, list) and isinstance(rust, list):
        return len(vanilla) == len(rust) and all(nbt_matches(a, b, None) for a, b in zip(vanilla, rust))
    if isinstance(vanilla, tuple) and isinstance(rust, tuple) and vanilla[0] in 'bsil' and rust[0] in 'bsil':
        # Structure templates keep their stored integer width; vanilla re-saves block entities with its own.
        return vanilla[1] == rust[1]
    return vanilla == rust


def omitted_on_save(key, rust):
    """Template keys that vanilla's codecs leave out when re-saving the loaded block entity."""
    if key == 'patterns' and rust[key] == []:
        return True  # BannerBlockEntity saves its patterns only when there are some
    # SignText saves filtered_messages only when some line differs from messages.
    return key == 'filtered_messages' and rust[key] == rust.get('messages')


def entity_matches(vanilla, rust):
    if vanilla is None:
        return False
    if rust is None:
        # A DUMMY pending entry in a proto chunk: vanilla creates the default block entity on demand.
        return nbt_matches(parse_nbt(vanilla[0])[0], {}, parse_nbt(vanilla[1])[0])
    return nbt_matches(parse_nbt(vanilla[0])[0], parse_nbt(rust[0])[0], parse_nbt(vanilla[1])[0])


def state_names():
    facts = json.loads((RESOURCES / 'facts.json').read_text())
    return [s[3].removeprefix('Block{').replace('}', '', 1) for s in facts['states']]


def assert_vanilla_ice_caves_feature_witness(chunks, names):
    """Pin the natural Ice Caves feature blocks in the selected vanilla chunk."""
    seed, x, z = ICE_CAVES_FEATURE_CHUNK
    chunk = chunks.get((x, z))
    if chunk is None:
        raise ValueError(f'vanilla Ice Caves feature witness chunk {(x, z)} is missing')
    if not any('minecraft:ice_caves' in row.split() for row in chunk['q'].values()):
        raise ValueError(f'vanilla Ice Caves feature witness chunk {(x, z)} lacks Ice Caves biomes')

    counts = Counter(
        names[int(state)].split('[', 1)[0]
        for row in chunk['y'].values()
        for state in row.split()
    )
    actual = {block: counts[block] for block in ICE_CAVES_FEATURE_COUNTS}
    if actual != ICE_CAVES_FEATURE_COUNTS:
        raise ValueError(
            f'vanilla Ice Caves feature witness seed {seed} chunk {(x, z)} has block counts '
            f'{actual!r}, expected {ICE_CAVES_FEATURE_COUNTS!r}'
        )
    return actual


def assert_vanilla_ice_caves_large_feature_witness(chunks, names):
    """Require packed-ice output from the natural large-icicle feature witness."""
    seed, x, z = ICE_CAVES_LARGE_FEATURE_CHUNK
    chunk = chunks.get((x, z))
    if chunk is None:
        raise ValueError(f'vanilla Ice Caves large-feature witness chunk {(x, z)} is missing')
    if not any('minecraft:ice_caves' in row.split() for row in chunk['q'].values()):
        raise ValueError(f'vanilla Ice Caves large-feature witness chunk {(x, z)} lacks Ice Caves biomes')

    packed_ice = sum(
        names[int(state)].split('[', 1)[0] == 'minecraft:packed_ice'
        for row in chunk['y'].values()
        for state in row.split()
    )
    if packed_ice == 0:
        raise ValueError(
            f'vanilla Ice Caves large-feature witness seed {seed} chunk {(x, z)} has no packed ice'
        )
    return packed_ice


def assert_ice_caves_spawn_site(chunks, names, site=ICE_CAVES_SPAWN_SITE):
    """Require the candidate's generated biome and block neighborhood in a dump."""
    seed, x, y, z = site
    pos = (x >> 4, z >> 4)
    chunk = chunks.get(pos)
    if chunk is None:
        raise ValueError(f'Ice Caves spawn-site chunk {pos} is missing')
    qrow = chunk['q'].get(y >> 2)
    if qrow is None:
        raise ValueError(f'Ice Caves spawn-site quart row y={y >> 2} is missing')
    qx, qz = (x & 15) >> 2, (z & 15) >> 2
    if qrow.split()[qz * 4 + qx] != 'minecraft:ice_caves':
        raise ValueError(f'Ice Caves spawn site seed {seed} at {x},{y},{z} is not in Ice Caves')

    def block_at(block_y):
        row = chunk['y'].get(block_y)
        if row is None:
            raise ValueError(f'Ice Caves spawn-site block row y={block_y} is missing')
        return names[int(row.split()[((z & 15) * 16) + (x & 15)])].split('[', 1)[0]

    actual = (block_at(y - 1), block_at(y), block_at(y + 1))
    expected = ('minecraft:packed_ice', 'minecraft:air', 'minecraft:air')
    if actual != expected:
        raise ValueError(f'Ice Caves spawn site seed {seed} at {x},{y},{z} has blocks {actual!r}, expected {expected!r}')
    return (x, y, z)


AIR = '0'
# A vault's config omits its default reward table when saved by vanilla; templates spell it out.
VAULT_REWARD = ('loot_table', ('str', 'minecraft:chests/trial_chambers/reward'))


def compare(vanilla, rust, names, label, limit=6, quiet=False):
    """Returns (differing chunks, differing blocks, differing biome cells, differing block entities)."""
    chunks = blocks = biomes = entities = 0
    for pos in sorted(vanilla):
        a, b = vanilla[pos], rust.get(pos)
        if b is None:
            print(f'  {label} chunk {pos}: missing from Sunrise output')
            chunks += 1
            continue
        block_diffs, biome_diffs, entity_diffs = [], [], []
        for y in sorted(a['y']):
            ra, rb = a['y'][y], b['y'].get(y)
            if ra == rb:
                continue
            if rb is None:
                # Above the noise height (Nether roof, End sky) Sunrise keeps no section; vanilla's is all air.
                if set(ra.split(' ')) != {AIR}:
                    block_diffs.append((pos[0] * 16, y, pos[1] * 16, 'non-air section', 'section missing'))
                continue
            for i, (u, v) in enumerate(zip(ra.split(' '), rb.split(' '))):
                if u != v:
                    block_diffs.append((pos[0] * 16 + i % 16, y, pos[1] * 16 + i // 16, names[int(u)], names[int(v)]))
        for q in sorted(a['q']):
            if q not in b['q']:
                continue  # biomes of sections Sunrise does not generate (above the noise height)
            if a['q'][q] != b['q'].get(q):
                for i, (u, v) in enumerate(zip(a['q'][q].split(' '), b['q'].get(q, '').split(' '))):
                    if u != v:
                        biome_diffs.append((pos[0] * 4 + i % 4, q, pos[1] * 4 + i // 4, u, v))
        for key in sorted(set(a['be']) | set(b['be'])):
            if not entity_matches(a['be'].get(key), b['be'].get(key)):
                entity_diffs.append((key, a['be'].get(key, [None])[0], (b['be'].get(key) or [None])[0]))
        # Scheduled ticks run once the chunk is live (leaves at a tree's edge, lake fluids).
        if a.get('t', []) != b.get('t', []):
            ta, tb = a.get('t', []), b.get('t', [])
            first = next((i for i, (u, v) in enumerate(zip(ta, tb)) if u != v), min(len(ta), len(tb)))
            block_diffs.append((pos[0] * 16, 0, pos[1] * 16, f'{len(ta)} ticks, #{first}: {ta[first] if first < len(ta) else "-"}',
                                f'{len(tb)} ticks, #{first}: {tb[first] if first < len(tb) else "-"}'))
        # Postprocessing marks: their fluids tick and their blocks are reshaped once the chunk is live.
        if a.get('p', []) != b.get('p', []):
            pa, pb = a.get('p', []), b.get('p', [])
            first = next((i for i, (u, v) in enumerate(zip(pa, pb)) if u != v), min(len(pa), len(pb)))
            extra = Counter(pb) - Counter(pa)
            missing = Counter(pa) - Counter(pb)
            block_diffs.append((pos[0] * 16, 0, pos[1] * 16,
                                f'{len(pa)} postprocessing marks, #{first}: {pa[first] if first < len(pa) else "-"}'
                                f' ({sum(missing.values())} not in Sunrise, e.g. {next(iter(missing), "-")})',
                                f'{len(pb)} marks, #{first}: {pb[first] if first < len(pb) else "-"}'
                                f' ({sum(extra.values())} not in vanilla, e.g. {next(iter(extra), "-")})'))
        if block_diffs or biome_diffs or entity_diffs:
            chunks += 1
            blocks += len(block_diffs)
            biomes += len(biome_diffs)
            entities += len(entity_diffs)
            if quiet:
                continue
            print(f'  {label} chunk {pos}: {len(block_diffs)} blocks, {len(biome_diffs)} biome cells, {len(entity_diffs)} block entities')
            for d in block_diffs[:limit]:
                print(f'    block {d[0]} {d[1]} {d[2]}: vanilla {d[3]} / sunrise {d[4]}')
            for d in biome_diffs[:2]:
                print(f'    biome quart {d[0]} {d[1]} {d[2]}: vanilla {d[3]} / sunrise {d[4]}')
            for d in entity_diffs[:3]:
                print(f'    block entity {d[0]}: vanilla {d[1]} / sunrise {d[2]}')
    return chunks, blocks, biomes, entities


def compare_noise_solid_rows(vanilla, rust, label, limit=6):
    """Compare 256-bit per-Y positive-density masks captured at the Noise boundary."""
    differences = []
    for pos in sorted(vanilla):
        a, b = vanilla[pos], rust.get(pos)
        if b is None:
            raise ValueError(f'{label} noise solid occupancy chunk {pos} is missing from Sunrise output')
        va, rb = a.get('o', {}), b.get('o', {})
        if not va or not rb:
            raise ValueError(f'{label} noise solid occupancy rows are missing for chunk {pos}')
        if set(va) != set(rb):
            raise ValueError(f'{label} noise solid occupancy Y ranges differ for chunk {pos}')
        differences.extend((pos, y, va[y], rb[y]) for y in sorted(va) if va[y] != rb[y])
    for pos, y, expected, actual in differences[:limit]:
        print(f'  {label} noise solid chunk {pos} y={y}: vanilla {expected} / sunrise {actual}')
    return len(differences)


def scan(oracle, binary, seed, dimension, radius):
    out = build_dir() / f'scan-{dimension}-{seed}.txt'
    oracle.run(out, ['scan', seed, dimension, -radius, -radius, radius, radius])
    starts = []
    for line in out.read_text().splitlines():
        t = line.split()
        if t and t[0] == 'start':
            starts.append((t[1], int(t[2]), int(t[3]), tuple(map(int, t[4:10]))))
    return starts


def compare_ice_caves_stages(oracle, binary, names, limit):
    fixtures = fixtures_for_mode(ice_caves=True)
    totals = Counter()
    os.environ['SUNRISE_PHASE'] = 'terrain'
    for stage in ICE_CAVES_STAGE_NAMES:
        os.environ['SUNRISE_STAGE'] = stage
        for seed, dimension, rect, label in fixtures:
            tag = f'{dimension}-{seed}-stage-{stage}-ice-caves'
            vanilla_path = build_dir() / f'vanilla-{tag}.txt'
            rust_path = build_dir() / f'rust-{tag}.txt'
            with ThreadPoolExecutor(2) as pool:
                rust_run = pool.submit(run_rust, binary, rust_path, seed, dimension, [rect])
                oracle.run(vanilla_path, ['dump', seed, dimension, rect])
                stderr = rust_run.result()
            for line in stderr.splitlines()[:5]:
                print('  sunrise:', line)
            vanilla, rust = parse(vanilla_path), parse(rust_path)
            result = compare(vanilla, rust, names, f'{tag} {label}', limit=limit)
            totals.update(dict(zip(('chunks', 'blocks', 'biomes', 'entities'), result)))
            solid_rows = 0
            if stage == 'noise':
                solid_rows = compare_noise_solid_rows(vanilla, rust, f'{tag} {label}', limit=limit)
                totals['solid_rows'] += solid_rows
            print(f'{tag}: {len(vanilla)} chunks, differing chunks {result[0]} (blocks {result[1]}, biome cells {result[2]}, block entities {result[3]}), solid occupancy rows {solid_rows}', flush=True)
    os.environ.pop('SUNRISE_STAGE', None)
    print(f'Ice Caves stage differences: {totals["chunks"]} chunks, {totals["blocks"]} blocks, {totals["biomes"]} biome cells, {totals["entities"]} block entities, {totals["solid_rows"]} Noise occupancy rows')
    if totals['chunks'] or totals['solid_rows']:
        sys.exit(1)


def compare_terrain_stages(oracle, binary, names, fixtures, limit):
    """Compare fresh Vanilla/Rust noise, surface, and carver snapshots."""
    totals = Counter()
    os.environ['SUNRISE_PHASE'] = 'terrain'
    for stage in ICE_CAVES_STAGE_NAMES:
        os.environ['SUNRISE_STAGE'] = stage
        for seed, dimension, rect, label in fixtures:
            tag = f'{dimension}-{seed}-stage-{stage}-focused'
            vanilla_path = build_dir() / f'vanilla-{tag}.txt'
            rust_path = build_dir() / f'rust-{tag}.txt'
            with ThreadPoolExecutor(2) as pool:
                rust_run = pool.submit(run_rust, binary, rust_path, seed, dimension, [rect])
                oracle.run(vanilla_path, ['dump', seed, dimension, rect])
                stderr = rust_run.result()
            for line in stderr.splitlines()[:5]:
                print('  sunrise:', line)
            vanilla, rust = parse(vanilla_path), parse(rust_path)
            result = compare(vanilla, rust, names, f'{tag} {label}', limit=limit)
            totals.update(dict(zip(('chunks', 'blocks', 'biomes', 'entities'), result)))
            solid_rows = 0
            if stage == 'noise':
                solid_rows = compare_noise_solid_rows(vanilla, rust, f'{tag} {label}', limit=limit)
                totals['solid_rows'] += solid_rows
            print(f'{tag}: {len(vanilla)} chunks, differing chunks {result[0]} '
                  f'(blocks {result[1]}, biome cells {result[2]}, block entities {result[3]}), '
                  f'solid occupancy rows {solid_rows}', flush=True)
    os.environ.pop('SUNRISE_STAGE', None)
    print(f'Focused stage differences: {totals["chunks"]} chunks, {totals["blocks"]} blocks, '
          f'{totals["biomes"]} biome cells, {totals["entities"]} block entities, '
          f'{totals["solid_rows"]} Noise occupancy rows')
    if totals['chunks'] or totals['solid_rows']:
        sys.exit(1)


def pick_structures(starts, per_kind, rng):
    by_kind = defaultdict(list)
    for s in starts:
        by_kind[s[0]].append(s)
    picked = []
    for kind, items in sorted(by_kind.items()):
        items.sort(key=lambda s: abs(s[1]) + abs(s[2]))
        # Nearest first, then random ones, so that variants (village types) differ.
        chosen = items[:1] + rng.sample(items[1:], min(per_kind - 1, len(items) - 1))
        picked.extend(chosen[:per_kind])
    return picked


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--seeds', type=int, default=3)
    parser.add_argument('--seed', type=int, action='append', help='run only this seed (repeatable)')
    parser.add_argument('--per-structure', type=int, default=2)
    parser.add_argument('--sites', type=int, default=6, help='terrain sites per overworld seed')
    parser.add_argument('--radius', type=int, default=1, help='chunk radius around each site')
    parser.add_argument('--scan-radius', type=int, default=180)
    parser.add_argument('--limit', type=int, default=6, help='block differences shown per chunk')
    parser.add_argument('--summary', action='store_true', help='one line per differing site')
    parser.add_argument('--rect', action='append', help='compare only this x0,z0,x1,z1 chunk rectangle (repeatable)')
    parser.add_argument('--filter', help='regex over structure names')
    parser.add_argument('--dimension', action='append')
    parser.add_argument('--phase', choices=['terrain', 'structures', 'full'], default='full', help='stop before features, or run structure pieces only')
    parser.add_argument('--terrain-only', action='store_true', help='skip the structure sites')
    parser.add_argument('--structures-only', action='store_true')
    parser.add_argument('--ice-caves', action='store_true', help='compare natural Ice Caves biome and feature witnesses (seed 0)')
    parser.add_argument('--ice-caves-stages', action='store_true', help='compare Noise, Surface, and Carvers snapshots for the natural Ice Caves witnesses')
    parser.add_argument('--stages', action='store_true', help='compare Noise, Surface, and Carvers snapshots for selected seeds and rectangles')
    args = parser.parse_args()
    if (args.ice_caves or args.ice_caves_stages) and (args.seed or args.rect or args.dimension or args.filter or args.phase != 'full'):
        parser.error('--ice-caves modes select their own seed, dimension, and chunks')
    os.environ['SUNRISE_PHASE'] = args.phase
    focused_fixtures = fixtures_for_mode(args.ice_caves)
    dimensions = sorted({dimension for _, dimension, _, _ in focused_fixtures}) if focused_fixtures else args.dimension or ['overworld', 'the_nether', 'the_end']
    oracle = Oracle()
    binary = rust_binary(test_support=args.ice_caves_stages or args.stages)
    names = state_names()
    if args.ice_caves_stages:
        compare_ice_caves_stages(oracle, binary, names, args.limit)
        return
    if args.stages:
        if not args.seed or not args.rect:
            parser.error('--stages requires at least one --seed and --rect')
        stage_fixtures = []
        for seed in args.seed:
            for dimension in (args.dimension or ['overworld']):
                for value in args.rect:
                    try:
                        coordinates = tuple(map(int, value.split(',')))
                    except ValueError:
                        parser.error('--rect must be x0,z0,x1,z1')
                    if len(coordinates) != 4:
                        parser.error('--rect must be x0,z0,x1,z1')
                    stage_fixtures.append((seed, dimension, value, 'selected stage fixture'))
        compare_terrain_stages(oracle, binary, names, stage_fixtures, args.limit)
        return
    build = build_dir()
    totals = Counter()
    biome_seen = set()
    structure_seen = Counter()
    started = time.time()
    seeds = sorted({seed for seed, _, _, _ in focused_fixtures}) if focused_fixtures else list(args.seed or SEEDS[:args.seeds])
    sampled = set() if focused_fixtures else set(seeds)
    if not focused_fixtures and not args.seed and not args.rect:
        seeds += [s for s, *_ in REGRESSIONS if s not in sampled]
    for seed in seeds:
        rng = random.Random(seed)
        for dimension in dimensions:
            rects, labels = [], []
            if focused_fixtures:
                selected = [fixture for fixture in focused_fixtures if fixture[:2] == (seed, dimension)]
                rects = [rect for _, _, rect, _ in selected]
                labels = [label for _, _, _, label in selected]
            elif args.rect:
                rects, labels = list(args.rect), [f'rect {r}' for r in args.rect]
            else:
                for s, d, rect, label in REGRESSIONS:
                    if (s, d) == (seed, dimension) and not (args.filter and not re.search(args.filter, label)):
                        rects.append(rect)
                        labels.append(label)
            r = args.radius
            if seed in sampled and not args.structures_only and not args.rect:
                spread = {'overworld': 5000, 'the_nether': 1500, 'the_end': 1800}[dimension]
                sites = [(0, 0)] + [(rng.randint(-spread, spread) // 16, rng.randint(-spread, spread) // 16) for _ in range(args.sites if dimension == 'overworld' else 2)]
                for cx, cz in sites:
                    rects.append(f'{cx - r},{cz - r},{cx + r},{cz + r}')
                    labels.append(f'terrain {cx},{cz}')
            if seed in sampled and not args.terrain_only and not args.rect:
                starts = scan(oracle, binary, seed, dimension, args.scan_radius if dimension == 'overworld' else 80)
                for kind, cx, cz, box in pick_structures(starts, args.per_structure, rng):
                    if args.filter and not re.search(args.filter, kind):
                        continue
                    rects.append(f'{cx - r},{cz - r},{cx + r},{cz + r}')
                    labels.append(f'{kind} {cx},{cz}')
                    structure_seen[kind] += 1
            if not rects:
                continue
            tag = f'{dimension}-{seed}-{args.phase}' + ('-ice-caves' if focused_fixtures else '') + ('-iso' if os.environ.get('SUNRISE_ISOLATED') else '') + ('-rect' if args.rect else '')
            vanilla_path, rust_path = build / f'vanilla-{tag}.txt', build / f'rust-{tag}.txt'
            t0 = time.time()
            # Vanilla and Sunrise generate the same chunks independently: run them side by side.
            with ThreadPoolExecutor(2) as pool:
                rust_run = pool.submit(run_rust, binary, rust_path, seed, dimension, rects)
                if not (os.environ.get('REUSE_VANILLA') and vanilla_path.exists()):
                    oracle.run(vanilla_path, ['dump', seed, dimension, *rects])
                t1 = time.time()
                stderr = rust_run.result()
            t2 = time.time()
            vanilla, rust = parse(vanilla_path), parse(rust_path)
            if args.ice_caves:
                assert_vanilla_ice_caves_feature_witness(vanilla, names)
                assert_vanilla_ice_caves_large_feature_witness(vanilla, names)
            for line in stderr.splitlines()[:5]:
                print('  sunrise:', line)
            counts = [0, 0, 0, 0]
            for rect, label in zip(rects, labels):
                x0, z0, x1, z1 = map(int, rect.split(','))
                part = {k: v for k, v in vanilla.items() if x0 <= k[0] <= x1 and z0 <= k[1] <= z1}
                one = compare(part, rust, names, f'{tag} {label}', limit=args.limit, quiet=args.summary)
                if one[0]:
                    print(f'{tag} {label}: {one[0]} chunks differ ({one[1]} blocks, {one[2]} biome cells, {one[3]} block entities)')
                counts = [a + b for a, b in zip(counts, one)]
            totals.update(dict(zip(['chunks', 'blocks', 'biomes', 'entities'], counts)))
            totals['compared'] += len(vanilla)
            for chunk in vanilla.values():
                for row in chunk['q'].values():
                    biome_seen.update(row)
            print(f'{tag}: {len(rects)} sites, {len(vanilla)} chunks, differing chunks {counts[0]} (blocks {counts[1]}, biome cells {counts[2]}, block entities {counts[3]}); vanilla {t1 - t0:.0f}s, both sides {t2 - t0:.0f}s', flush=True)
    print(f'Compared {totals["compared"]} chunks across {len(biome_seen)} biomes and {sum(structure_seen.values())} structure sites in {time.time() - started:.0f}s')
    print('structure sites:', dict(sorted(structure_seen.items())))
    print(f'Differences: {totals["chunks"]} chunks, {totals["blocks"]} blocks, {totals["biomes"]} biome cells, {totals["entities"]} block entities')
    if totals['chunks']:
        sys.exit(1)


if __name__ == '__main__':
    main()
