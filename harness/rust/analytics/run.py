#!/usr/bin/env python3
"""Run immutable cumulative transformation and downstream-read comparisons."""
import argparse, csv, datetime, hashlib, json, os, shutil, subprocess, sys
from pathlib import Path
ROOT=Path(__file__).resolve().parent
sys.path.insert(0,str(ROOT.parent))
import bootstrap

def call(*args):
    return subprocess.check_output(list(map(str,args)),cwd=ROOT,text=True).strip()

def verify_source():
    bootstrap.fetch('iop-current', 'iopsystems/histogram', bootstrap.IOP_REV, bootstrap.IOP_SHA256)
    return {'commit': bootstrap.IOP_REV, 'status': bootstrap.IOP_STATUS, 'archive_sha256': bootstrap.IOP_SHA256}

def governor(cpu):
    """Not every host exposes cpufreq (virtual machines often do not)."""
    try: return Path(f'/sys/devices/system/cpu/cpu{cpu}/cpufreq/scaling_governor').read_text().strip()
    except OSError: return 'unavailable'

def write_csv(path, rows):
    with path.open('w') as file:
        writer=csv.DictWriter(file,fieldnames=list(rows[0]));writer.writeheader();writer.writerows(rows)

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output',type=Path,required=True)
    parser.add_argument('--rounds',type=int,default=7)
    parser.add_argument('--cpu',type=int,default=0)
    args=parser.parse_args()
    if args.rounds < 1: parser.error('rounds must be positive')
    out=args.output.resolve()
    if out.exists(): parser.error('output must be a new directory')
    rust_flags=bootstrap.rust_flags(os.environ)
    out.mkdir(parents=True)
    meta={'status':'running','arguments':{'rounds':args.rounds,'cpu':args.cpu},
          'started_utc':datetime.datetime.now(datetime.timezone.utc).isoformat(),
          'environment':{'RUSTFLAGS':rust_flags},'source':verify_source(),'compiler':call('rustc','-Vv'),'cpu':call('lscpu'),
          'glibc':call('ldd','--version'),'frequency_policy':governor(args.cpu)}
    def save(): (out/'metadata.json').write_text(json.dumps(meta,indent=2)+'\n')
    save()
    try:
        for name,flags in [('timing',[]),('memory',['--features','meter'])]:
            subprocess.run(['cargo','build','--release','--locked','--offline','--target-dir',f'target/{name}',*flags],cwd=ROOT,check=True)
        binary=ROOT/'target/timing/release/histogram-analytics-study'
        meter=ROOT/'target/memory/release/histogram-analytics-study'
        meta['binary_sha256']={name:hashlib.sha256(path.read_bytes()).hexdigest() for name,path in [('timing',binary),('memory',meter)]}
        files=[ROOT/'Cargo.toml',ROOT/'Cargo.lock',*ROOT.glob('*.py'),*ROOT.glob('src/*.rs')]
        meta['files_sha256']={str(p.relative_to(ROOT)):hashlib.sha256(p.read_bytes()).hexdigest() for p in files}
        for path in files:
            dest=out/'source-at-run'/path.relative_to(ROOT);dest.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(path,dest)
        save()
        print(call(binary,'check'),flush=True)
        print(call(meter,'meter-check'),flush=True)
        print('Timing 210 cases in randomized blocks',flush=True)
        with (out/'timing.csv').open('w') as file:
            subprocess.run(['taskset','-c',str(args.cpu),str(binary),'perf',str(args.rounds)],stdout=file,check=True)
        rows=[]
        for width in ['u64','u32']:
            for shape in ['shared8','shared2048','shifted2048']:
                for windows in [2,8,64]:
                    for method in ['left_fold','balanced','dense_adapter']:
                        rows.append(json.loads(call('taskset','-c',args.cpu,meter,'census',width,shape,windows,method)))
                for method in ['direct_downsample','dense_downsample']:
                    rows.append(json.loads(call('taskset','-c',args.cpu,meter,'census',width,shape,1,method)))
        write_csv(out/'census.csv',rows)
        verify_source()
        if any(hashlib.sha256((ROOT/p).read_bytes()).hexdigest()!=digest for p,digest in meta['files_sha256'].items()): raise ValueError('Measured source changed during run')
        meta['status']='complete';meta['finished_utc']=datetime.datetime.now(datetime.timezone.utc).isoformat();save()
        print('Complete: timing and allocation census',flush=True)
    except BaseException:
        meta['status']='failed';save();raise

if __name__=='__main__': main()
