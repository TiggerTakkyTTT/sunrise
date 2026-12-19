#!/usr/bin/env python3
"""Compare chunk generation for all four biome-source kinds with pinned vanilla."""
import argparse
import json
import os
from pathlib import Path
import platform
import random
import subprocess
import sys
import zipfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import lab, test_rust_parity as base, test_worldgen_parity as worldgen


def generated_in_below_zero_retrogen():
    """Expand the 26.4 vanilla registry tag from the prepared data resources."""
    root = lab.ROOT / ".local/sunrise-client/26.4/data"

    def expand(tag, visiting):
        namespace, separator, name = tag.partition(":")
        if not separator:
            namespace, name = "minecraft", namespace
        if tag in visiting:
            raise ValueError(f"cyclic biome tag reference: {tag}")
        path = root / namespace / "tags/worldgen/biome" / f"{name}.json"
        values = json.loads(path.read_text(encoding="utf-8"))["values"]
        members = set()
        for value in values:
            identifier = value["id"] if isinstance(value, dict) else value
            if identifier.startswith("#"):
                members.update(expand(identifier[1:], visiting | {tag}))
            else:
                members.add(identifier if ":" in identifier else f"{namespace}:{identifier}")
        return members

    return sorted(expand("minecraft:generated_in_below_zero_retrogen", set()))


def natural_ice_caves_candidates(bundle):
    """Deterministic 26.4 natural Ice Caves sites at multiple depths and seeds."""
    setting = "minecraft:overworld"
    noise = json.loads(bundle["settings"][setting])["noise"]
    minimum, height = noise["min_y"], noise["height"]
    if (minimum, height) != (-64, 384):
        raise ValueError("natural Ice Caves witness expects the 26.4 Overworld noise height")

    # The first pair straddles a chunk edge at y=-18. The second is at y=-14
    # beside a warmer biome. The third uses another seed and is at y=-34 beside
    # deep cold ocean. The oracle selector verifies all neighboring outcomes.
    sites = [
        (0, -7637, -1461, 2, -5, 0, 0, -4),
        (0, -7638, -1459, 2, -4, 0, -4, 0),
        (20260607, 3312, 8139, 3, -9, 2, 0, 4),
    ]
    candidates = []
    for seed, cx, cz, quart_x, quart_y, quart_z, delta_x, delta_z in sites:
        sample = [cx * 16 + quart_x * 4 + 2, quart_y * 4 + 2, cz * 16 + quart_z * 4 + 2]
        neighbor = sample.copy()
        neighbor[0] += delta_x
        neighbor[2] += delta_z
        candidates.append({
            "setting": setting, "preset": "minecraft:overworld", "seed": seed, "legacy": False,
            "cx": cx, "cz": cz, "min": minimum, "height": height,
            "write_min": minimum, "write_max": minimum + height - 1,
            "queries": [sample, neighbor], "repeats": 1,
        })
    return candidates


def select_ice_caves_fixtures(fixtures, bundle):
    """Keep fixed-biome retrogen witnesses and add natural multi-seed candidates."""
    selected = [
        f for f in fixtures
        if f.get("retrogen", False) and f.get("fixed_biome") == "minecraft:ice_caves"
    ]
    if not selected:
        raise ValueError("no fixed-biome Ice Caves fixtures in corpus")
    return [*selected, *natural_ice_caves_candidates(bundle)]


def oracle_query_outputs(lines, fixtures):
    """Read vanilla's block-level query results from complete chunk-generation output."""
    rows = iter(lines)
    outputs = []

    def take(expected=None, prefix=None):
        row = next(rows, None)
        if (
            row is None
            or (expected is not None and row != expected)
            or (prefix is not None and not row.startswith(prefix))
        ):
            raise ValueError("unexpected vanilla biome-generation output")
        return row

    for fixture in fixtures:
        result = []
        sections = fixture["height"] // 16
        for repeat in range(fixture["repeats"]):
            take(expected=f"fill {repeat}")
            for section in range(sections):
                take(expected=f"section {section}")
                for _ in range(64):
                    take(prefix="biome ")
            for _ in fixture["queries"]:
                result.append(take(prefix="query ")[6:])
        outputs.append(result)
    if next(rows, None) is not None:
        raise ValueError("extra vanilla biome-generation output")
    return outputs


def biome_temperatures(jar):
    """Read actual biome temperatures from an authenticated vanilla JAR."""
    prefix = "data/minecraft/worldgen/biome/"
    temperatures = {}
    with zipfile.ZipFile(jar) as archive:
        for name in archive.namelist():
            if name.startswith(prefix) and name.endswith(".json"):
                identifier = "minecraft:" + name[len(prefix):-5]
                temperatures[identifier] = json.loads(archive.read(name))["temperature"]
    return temperatures


def select_natural_ice_caves_candidates(fixtures, query_outputs, temperatures):
    """Require two vanilla Ice Caves sites, one with a warmer adjacent biome."""
    if len(fixtures) != len(query_outputs):
        raise ValueError("biome-generation fixture and oracle output counts differ")
    ice_temperature = temperatures.get("minecraft:ice_caves")
    if ice_temperature is None:
        raise ValueError("vanilla biome data lacks the Ice Caves temperature")
    selected = []
    warmer_neighbor = False
    for fixture, outputs in zip(fixtures, query_outputs):
        if fixture.get("source", "multi") != "multi" or fixture.get("retrogen", False):
            continue
        queries = fixture["queries"]
        if (
            len(queries) >= 2
            and len(outputs) >= 2
            and outputs[0] == "minecraft:ice_caves"
            and outputs[1] != outputs[0]
        ):
            if sum(abs(a - b) for a, b in zip(queries[0], queries[1])) != 4:
                continue
            selected.append(fixture)
            neighbor_temperature = temperatures.get(outputs[1])
            if neighbor_temperature is not None and neighbor_temperature > ice_temperature:
                warmer_neighbor = True
    distinct_sites = {
        (fixture["seed"], fixture["cx"], fixture["cz"], fixture["queries"][0][1])
        for fixture in selected
    }
    if len(distinct_sites) < 2:
        raise ValueError("vanilla multi-noise candidates lack two distinct Ice Caves samples beside a different biome")
    if not warmer_neighbor:
        raise ValueError("vanilla multi-noise candidates lack an Ice Caves sample beside a warmer biome")
    if len({fixture["seed"] for fixture in selected}) < 2:
        raise ValueError("vanilla multi-noise candidates lack Ice Caves samples from multiple seeds")
    return selected


def corpus(bundle):
    for setting,raw in sorted(bundle['settings'].items()):
        value=json.loads(raw);minimum=value['noise']['min_y'];height=value['noise']['height']
        for preset in sorted(bundle['presets']):
            for legacy in [False,True]:
                for seed,cx,cz in [(0,0,0),(-1,-2,3),(0x123456789abcdef,1875000,-1875000)]:
                    queries=[[cx*16+x,y,cz*16+z] for x in [-1,0,2,7,15,16] for z in [-1,0,2,7,15,16] for y in [minimum-20,minimum,minimum+17,minimum+height-1,minimum+height+20]]
                    yield {'setting':setting,'preset':preset,'seed':seed,'legacy':legacy,'cx':cx,'cz':cz,'min':minimum,'height':height,'write_min':minimum+(17 if seed==-1 else 0),'write_max':minimum+height-1-(17 if seed==-1 else 0),'queries':queries,'repeats':2 if seed==0 else 1}


        for source in ['fixed','checkerboard','end']:
            for legacy in [False,True]:
                for seed,cx,cz,scale in [(0,0,0,2),(-1,65,0,0),(2,-65,1,30),(-2**63,1875000,-1875000,62)]:
                    queries=[[cx*16+x,y,cz*16+z] for x in [-1,0,7,15,16] for z in [-1,0,7,15,16] for y in [minimum-1,minimum+17,minimum+height]]
                    yield {'setting':setting,'preset':'minecraft:overworld','source':source,'scale':scale,'seed':seed,'legacy':legacy,'cx':cx,'cz':cz,'min':minimum,'height':height,'write_min':minimum,'write_max':minimum+height-1,'queries':queries,'repeats':2 if seed==0 else 1}

    for setting,raw in sorted(bundle['settings'].items()):
        value=json.loads(raw);minimum=value['noise']['min_y'];height=value['noise']['height']
        if minimum != -64: continue
        for legacy in [False,True]:
            for mode in ['multi_overworld','multi_nether','fixed','cave_fixed','checkerboard','end']:
                for sample,(seed,cx,cz) in enumerate([(0,0,0),(-1,-2,3),(0x123456789abcdef,1875000,-1875000),(17,-1,0)]):
                    queries=[[cx*16+x,y,cz*16+z] for x in [-1,0,7,15,16] for z in [-1,0,7,15,16] for y in [-65,-64,-17,-1,0,1,minimum+height-1,minimum+height]]
                    fixture={'setting':setting,'preset':'minecraft:nether' if mode=='multi_nether' else 'minecraft:overworld','seed':seed,'legacy':legacy,'cx':cx,'cz':cz,'min':minimum,'height':height,'write_min':-64,'write_max':-1,'retrogen':True,'queries':queries,'repeats':2,'scale':2}
                    if not mode.startswith('multi_'):fixture['source']='fixed' if mode=='cave_fixed' else mode
                    if mode=='cave_fixed':fixture['fixed_biome']=['minecraft:lush_caves','minecraft:dripstone_caves','minecraft:deep_dark','minecraft:ice_caves'][sample]
                    yield fixture


def main():
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument("--prepare",action="store_true");parser.add_argument("--ice-caves",action="store_true",help="Run fixed-biome retrogen and natural multi-noise Ice Caves witnesses.");args=parser.parse_args()
    build=lab.LOCAL/"rust-biome-generation-parity";build.mkdir(parents=True,exist_ok=True)
    report_path=build/("report-ice-caves.json" if args.ice_caves else "report.json");report_path.unlink(missing_ok=True)
    if args.prepare:lab.prepare()
    lock,jars,libraries=base.verify_artifacts()
    oracle=lab.ROOT/"mods/sunrise/src/test/java/dev/sunriselab/parity/VanillaBiomeGenerationOracle.java"
    exporter=oracle.with_name("VanillaBiomeExport.java")
    sources=[oracle,exporter,Path(__file__),lab.ROOT/"tools/test_worldgen_parity.py",lab.ROOT/"tools/test_rust_parity.py",lab.ROOT/"tools/lab.py",lab.ROOT/"Cargo.toml",lab.ROOT/"Cargo.lock",lab.ROOT/"crates/sunrise-core/Cargo.toml",lab.ROOT/"crates/sunrise-world/Cargo.toml",
             *sorted((lab.ROOT/"crates/sunrise-core/src").rglob("*.rs")),*sorted((lab.ROOT/"crates/sunrise-world/src").rglob("*.rs")),lab.ROOT/"crates/sunrise-world/examples/probe/biome_generation_fixture.rs"]
    tested_sources=base.source_hashes(sources)
    classes=build/"classes";classes.mkdir(exist_ok=True)
    def run(command,name):
        with (build/(name+".log")).open("w",encoding="utf-8") as log:subprocess.run(list(map(str,command)),cwd=lab.ROOT,check=True,timeout=3600,stdout=log,stderr=subprocess.STDOUT)
    dependency_path=os.pathsep.join(map(str,libraries))
    run(["javac","--release",lock["minecraft"]["java_major"],"-proc:none","-cp",str(jars["server"])+os.pathsep+dependency_path,"-d",classes,oracle,exporter],"compile-java")
    bundle={}
    for field,kind in [('noises','noise'),('densities','density_function'),('settings','noise_settings')]:
        resources=worldgen.registry_resources(jars['server'],kind)
        if not resources or resources!=worldgen.registry_resources(jars['client'],kind):raise ValueError('reference '+kind+' resources differ')
        prefix='data/minecraft/worldgen/'+kind+'/'
        bundle[field]={'minecraft:'+name[len(prefix):-5]:raw for name,raw in resources.items()}
    bundle['generated_in_below_zero_retrogen']=generated_in_below_zero_retrogen()
    exports=[]
    for side,jar in jars.items():
        path=build/f'presets-{side}.json';exports.append(path)
        run(['java','-Xmx512M','-cp',os.pathsep.join([str(classes),str(jar),dependency_path]),'dev.sunriselab.parity.VanillaBiomeExport',path],side+'-export')
        presets=json.loads(path.read_text())
        if not presets or ('presets' in bundle and presets!=bundle['presets']):raise ValueError('reference biome preset tables differ')
        bundle['presets']=presets
    registries=build/'registries.json';registries.write_text(json.dumps(bundle,separators=(',',':')),encoding='utf-8')
    fixtures=list(corpus(bundle))
    if args.ice_caves:
        fixtures=select_ice_caves_fixtures(fixtures,bundle)
    inputs=build/'inputs.txt';inputs.write_text(''.join(json.dumps(f,separators=(',',':'))+'\n' for f in fixtures),encoding='utf-8')
    fixture_paths=[inputs,registries,*exports];tested_fixtures=base.source_hashes(fixture_paths)
    run(["cargo","build","--profile","fast","-p","sunrise-world","--example","world_probe"],"compile-rust")
    metadata=json.loads(subprocess.check_output(["cargo","metadata","--no-deps","--format-version","1"],cwd=lab.ROOT,text=True))
    binary=Path(metadata["target_directory"])/"fast/examples"/("world_probe.exe" if os.name=="nt" else "world_probe")
    run([binary,"biome_generation_fixture",build],"rust")
    references=[]
    selected_natural=None
    for side,jar in jars.items():
        reference=build/f"{side}.txt"
        run(["java","-Xmx512M","-cp",os.pathsep.join([str(classes),str(jar),dependency_path]),"dev.sunriselab.parity.VanillaBiomeGenerationOracle",side,build],side)
        matched=base.compare(reference,build/"rust.txt")
        references.append({"side":side,"jar_sha256":lab.digest(jar,"sha256"),"output_sha256":lab.digest(reference,"sha256"),"matched_output_lines":matched})
        print(f"{side}: {matched:,} biome-generation output lines match Rust",flush=True)
        if args.ice_caves:
            selected=select_natural_ice_caves_candidates(
                fixtures,
                oracle_query_outputs(reference.read_text(encoding="utf-8").splitlines(),fixtures),
                biome_temperatures(jar),
            )
            if selected_natural is not None and selected != selected_natural:
                raise ValueError("client and server vanilla selected different natural Ice Caves fixtures")
            selected_natural=selected
    base.ensure_sources_unchanged(sources,tested_sources);base.ensure_sources_unchanged(fixture_paths,tested_fixtures)
    report={"schema":1,"selection":"ice-caves" if args.ice_caves else "all","minecraft":lock["minecraft"]["version"],"manifest_sha1":lock["minecraft"]["manifest_sha1"],"platform":platform.platform(),
            "java":subprocess.check_output(["java","--version"],text=True).splitlines()[0],"rustc":subprocess.check_output(["rustc","--version"],text=True).strip(),
            "fixtures":len(fixtures),"retrogen_fixtures":sum(f.get("retrogen",False) for f in fixtures),"fills":sum(f["repeats"] for f in fixtures),"biome_values":sum(f["repeats"]*f["height"]*4 for f in fixtures),"block_queries":sum(f["repeats"]*len(f["queries"]) for f in fixtures),"preset_entries":{name:len(json.loads(raw)) for name,raw in bundle["presets"].items()},"source_fixtures":{name:sum(f.get("source","multi")==name for f in fixtures) for name in ["multi","fixed","checkerboard","end"]},
            "sources_sha256":tested_sources,"fixtures_sha256":tested_fixtures,"rust_output_sha256":lab.digest(build/"rust.txt","sha256"),"references":references,
            "scope":"Actual ChunkGenerator.doCreateNoiseBiomes through NoiseBasedChunkGenerator with empty Blender, in ordinary and below-zero upgrade modes. Both bundled Overworld/Nether multi-noise preset tables are independently exported from authenticated JARs; Rust imports quantized tables and compiles climate routers itself. All seven bundled routers, both random modes, multiple seeds and distant positive/negative chunks are tested. Complete section biome values and subsequent BiomeManager block lookups are compared, including repeated generation with fresh density contexts and persistent previous-leaf search state, and generation bounds excluding top/bottom sections. Holders are identity placeholders; no biome properties are evaluated. Fixed, checkerboard and End source fixtures also run actual chunk generation through every bundled router, including real seeded End erosion, the central-island shortcut, distant coordinates and wrapped checkerboard shifts. Retrogen cases initialize patterned old biome columns, install actual below-zero metadata with a full target on an empty persisted-stage ProtoChunk, and use its native generation height. Four below-zero noise settings, all source kinds, fixed candidates for lush caves, dripstone caves, deep dark, and Ice Caves, both random modes, signed/distant seeds and repeated fills are compared. The targeted Ice Caves selection checks two actual natural multi-noise Overworld sites at distinct chunk coordinates and depths: one neighboring a different biome across a chunk edge, and another adjacent to a biome warmer than Ice Caves according to vanilla 26.4 biome temperatures. Above-zero stored biomes remain checked alongside regenerated sections and block-level biome zoom. Rust composes seeded candidate resolvers with the independently tested retention fill. Preset builders, complete biome-source codecs, nonempty blending, complete terrain-stage scheduling and complete generated worlds remain pending."}

    lab.write_json(report_path,report);print(f"Scoped biome-generation parity passed: {report_path}")


if __name__=="__main__":main()
