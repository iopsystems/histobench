#!/usr/bin/env python3
"""Sequential compaction timing, allocation census and fresh-process RSS trials."""
import argparse
import csv
import datetime
import hashlib
import json
import os
from pathlib import Path
import random
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parent))
import bootstrap

def call(*args):
    return subprocess.check_output(list(map(str, args)), cwd=ROOT, text=True).strip()

def verify_source():
    bootstrap.fetch('iop-current', 'iopsystems/histogram', bootstrap.IOP_REV, bootstrap.IOP_SHA256)
    return {'commit': bootstrap.IOP_REV, 'status': bootstrap.IOP_STATUS, 'archive_sha256': bootstrap.IOP_SHA256}

def governor(cpu):
    """Not every host exposes cpufreq (virtual machines often do not)."""
    try: return Path(f'/sys/devices/system/cpu/cpu{cpu}/cpufreq/scaling_governor').read_text().strip()
    except OSError: return 'unavailable'

def write_csv(path,rows):
    with path.open('w') as file:
        writer=csv.DictWriter(file,fieldnames=list(rows[0]));writer.writeheader();writer.writerows(rows)

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output',type=Path,required=True)
    parser.add_argument('--rounds',type=int,default=7)
    parser.add_argument('--rss-rounds',type=int,default=3)
    parser.add_argument('--bank',type=int,default=256)
    parser.add_argument('--cpu',default='0')
    args=parser.parse_args()
    if min(args.rounds,args.rss_rounds,args.bank)<1: parser.error('counts must be positive')
    out=args.output.resolve()
    if out.exists(): parser.error('output must be a new directory')
    rust_flags=bootstrap.rust_flags(os.environ)
    out.mkdir(parents=True)
    metadata={'status':'running','started_utc':datetime.datetime.now(datetime.timezone.utc).isoformat(),
              'arguments':{k:str(v) if isinstance(v,Path) else v for k,v in vars(args).items()},
              'environment':{'RUSTFLAGS':rust_flags},'source':verify_source(),'compiler':call('rustc','-Vv'),'cpu':call('lscpu'),
              'glibc':call('ldd','--version'),'frequency_policy':governor(0)}
    def save(): (out/'metadata.json').write_text(json.dumps(metadata,indent=2)+'\n')
    save()
    try:
        for name,extra in [('timing',[]),('memory',['--features','meter'])]:
            subprocess.run(['cargo','build','--release','--locked','--offline','--target-dir',f'target/{name}',*extra],cwd=ROOT,check=True)
        binary=ROOT/'target/timing/release/histogram-compaction-study'
        meter=ROOT/'target/memory/release/histogram-compaction-study'
        metadata['binary_sha256']={name:hashlib.sha256(path.read_bytes()).hexdigest() for name,path in [('timing',binary),('memory',meter)]}
        files=[ROOT/'Cargo.toml',ROOT/'Cargo.lock',*ROOT.glob('*.py'),*ROOT.glob('src/*.rs')]
        metadata['files_sha256']={str(p.relative_to(ROOT)):hashlib.sha256(p.read_bytes()).hexdigest() for p in files}
        for path in files:
            dest=out/'source-at-run'/path.relative_to(ROOT);dest.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(path,dest)
        save()
        print(call(meter,'meter-check'),flush=True)
        full=int(call(binary,'geometry'))
        occupied=[0,1,10,100,1000,2423,full]
        metadata['occupancies']=occupied;save()
        print('Timing 84 cases in randomized blocks',flush=True)
        with (out/'timing.csv').open('w') as file:
            subprocess.run(['taskset','-c',args.cpu,str(binary),'perf',str(args.rounds)],stdout=file,check=True)
        census=[]
        for kind in range(4):
            for n in occupied:
                for compact in [0,1]:
                    census.append(json.loads(call('taskset','-c',args.cpu,meter,'census',kind,n,compact)))
        write_csv(out/'census.csv',census)
        rss=[]
        for block in range(args.rss_rounds):
            cases=[(kind,n,mode) for kind in range(4) for n in occupied for mode in range(3)]
            random.Random(500+block).shuffle(cases)
            for kind,n,mode in cases:
                row=json.loads(call('taskset','-c',args.cpu,binary,'rss',kind,n,mode,args.bank))
                rss.append({'round':block,**row})
            print(f'RSS block {block+1}/{args.rss_rounds} complete',flush=True)
        write_csv(out/'rss.csv',rss)
        if any(hashlib.sha256((ROOT/p).read_bytes()).hexdigest()!=digest for p,digest in metadata['files_sha256'].items()):
            raise ValueError('Measured source changed during run')
        verify_source()
        metadata['status']='complete';metadata['finished_utc']=datetime.datetime.now(datetime.timezone.utc).isoformat();save()
    except BaseException:
        metadata['status']='failed';save();raise
    print(f'Results: {out}',flush=True)

if __name__=='__main__': main()
