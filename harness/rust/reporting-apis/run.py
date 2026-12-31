#!/usr/bin/env python3
"""Run the native reporting API benchmark from the checksum-pinned main source."""
import argparse, csv, datetime, hashlib, json, os, re, shutil, subprocess, sys, tempfile
from pathlib import Path
HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(ROOT))
from bootstrap import IOP_REV, IOP_STATUS, IOP_SHA256, rust_flags, main as verify_sources

def digest(path): return hashlib.sha256(path.read_bytes()).hexdigest()

def block(text, marker):
    start = text.index(marker); opening = text.index('{', start); depth = 1; end = opening + 1
    while depth:
        depth += (text[end] == '{') - (text[end] == '}'); end += 1
    return text[start:end]

def target_label(target):
    """How metadata names the build directory: never by a local path, since it may be published."""
    return str(target.relative_to(ROOT)) if target.is_relative_to(ROOT) else '<external>'

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--fetch', action='store_true', help='Cache locked registry dependencies before offline checks and timing')
    parser.add_argument('--target-dir', type=Path, default=ROOT/'target/reporting-apis')
    args = parser.parse_args(); out = args.output.resolve(); target = args.target_dir.resolve()
    if out.exists(): parser.error('Output must be a new directory')
    rust_flags(os.environ); verify_sources(); out.mkdir(parents=True)
    source = Path(tempfile.mkdtemp(prefix='histogram-reporting-source-'))
    shutil.copytree(ROOT/'vendor/iop-current', source, dirs_exist_ok=True)
    shutil.copy2(HERE/'Cargo.lock',source/'Cargo.lock')
    shutil.copytree(source,out/'source-at-run')
    initial_sources={str(p.relative_to(source)):digest(p) for p in source.rglob('*') if p.is_file()}
    shutil.copy2(ROOT/'vendor/iop-current.tar.gz', out/'histogram-source.tar.gz')
    shutil.copy2(Path(__file__), out/'run.py'); shutil.copy2(ROOT/'bootstrap.py', out/'bootstrap.py')
    env = os.environ.copy(); env['CARGO_TARGET_DIR'] = str(target); env['CARGO_INCREMENTAL'] = '0'
    bench_args = ['cargo','bench','--locked','--offline','--bench','report_reuse','--','--sample-size','20','--measurement-time','0.2','--warm-up-time','0.1','--nresamples','1000','--noplot']
    meta = dict(status='running', commit=IOP_REV, source_status=IOP_STATUS,
                pull_request='https://github.com/iopsystems/histogram/pull/34',
                started_utc=datetime.datetime.now(datetime.timezone.utc).isoformat(), cpu=0,
                cases=88, samples_per_case=20, warmup_seconds=.1, measurement_seconds=.2,
                bootstrap_resamples=1000, command='taskset -c 0 '+' '.join(bench_args),
                archive_sha256=IOP_SHA256, environment={k:env.get(k) for k in ['RUSTFLAGS','CARGO_INCREMENTAL','CARGO_TARGET_DIR']})
    meta['environment']['CARGO_TARGET_DIR'] = target_label(target)
    def save(): (out/'metadata.json').write_text(json.dumps(meta,indent=2)+'\n')
    def run(args, name):
        print('Running:', ' '.join(args), flush=True)
        with (out/name).open('w') as log: subprocess.run(args,cwd=source,env=env,stdout=log,stderr=subprocess.STDOUT,check=True)
    meta['source_sha256']=initial_sources
    meta['lockfile_sha256']=digest(HERE/'Cargo.lock')
    save()
    try:
        if args.fetch: run(['cargo','fetch','--locked'],'fetch.log')
        for args,name in [(['rustc','-Vv'],'rustc.txt'),(['lscpu'],'cpu.txt'),
                          (['cargo','test','--locked','--offline','--all-features'],'tests-debug.log'),
                          (['cargo','test','--release','--locked','--offline','--all-features'],'tests-release.log')]: run(args,name)
        criterion = target/'criterion'
        if criterion.exists():
            for p in criterion.glob('report_reuse_*'): shutil.rmtree(p)
        run(['taskset','-c','0',*bench_args], 'criterion.log')
        rows=[]
        for p in sorted(criterion.glob('report_reuse_*/**/new/benchmark.json')):
            b=json.loads(p.read_text()); parts=b['group_id'].split('/'); width,gp,shape=parts[1:]
            estimate=json.loads((p.parent/'estimates.json').read_text())['median']
            assert len(json.loads((p.parent/'sample.json').read_text())['times'])==20
            rows.append(dict(width=width,gp=int(gp[2:]),shape=shape,method=b['function_id'],query=b.get('value_str') or 'lifecycle',median_ns=estimate['point_estimate'],ci95_low_ns=estimate['confidence_interval']['lower_bound'],ci95_high_ns=estimate['confidence_interval']['upper_bound']))
            dest=out/'raw'/b['directory_name']; dest.mkdir(parents=True)
            for name in ['benchmark.json','estimates.json','sample.json']:shutil.copy2(p.parent/name,dest/name)
        assert len(rows)==88, len(rows)
        with (out/'summary.csv').open('w') as file:
            writer=csv.DictWriter(file,fieldnames=list(rows[0]));writer.writeheader();writer.writerows(rows)
        # The earlier supplement records hashes of the recorder code/state before
        # the reporting changes. Verify those same regions in the measured source.
        reference=json.loads((HERE/'recording-reference.json').read_text())
        shutil.copy2(HERE/'recording-reference.json',out/'recording-reference.json')
        for key,expected in reference['regions_sha256'].items():
            name,marker=key.split(':',1)
            actual=hashlib.sha256(block((source/name).read_text(),marker).encode()).hexdigest()
            assert actual==expected,key
        (out/'recording-check.json').write_text(json.dumps({'unchanged_from':reference['commit'],'reference_base':reference['verified_base'],'regions_sha256':reference['regions_sha256'],'status':'identical','note':reference.get('note'),'changed_since_previous':reference.get('changed_since_previous',[])},indent=2)+'\n')
        meta['source_sha256']={str(p.relative_to(source)):digest(p) for p in source.rglob('*') if p.is_file()}
        assert meta['source_sha256']==initial_sources, 'Measured source changed during run'
        verify_sources()
        for name,h in initial_sources.items():
            original=HERE/'Cargo.lock' if name=='Cargo.lock' else ROOT/'vendor/iop-current'/name
            assert digest(original)==h,name
        meta['benchmark_binary_sha256']={p.name:digest(p) for p in (target/'release').rglob('report_reuse*') if p.is_file() and p.suffix=='' and os.access(p,os.X_OK)}
        assert meta['benchmark_binary_sha256'], 'Benchmark binary not found'
        meta['sha256']={str(p.relative_to(out)):digest(p) for p in out.rglob('*') if p.is_file() and p.name!='metadata.json'}
        meta['status']='complete';meta['finished_utc']=datetime.datetime.now(datetime.timezone.utc).isoformat();save()
    except BaseException:
        meta['status']='failed';save();raise
    finally:
        shutil.rmtree(source)
    print(f'Complete: {len(rows)} reporting API cases at {IOP_REV}',flush=True)

if __name__=='__main__':main()
