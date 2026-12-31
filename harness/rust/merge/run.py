#!/usr/bin/env python3
"""Measure checked merge kernels separately from native API and reporting costs."""
import argparse,csv,datetime,hashlib,json,os,shutil,subprocess,sys
from pathlib import Path
ROOT=Path(__file__).resolve().parent
STUDY=ROOT.parent
sys.path.insert(0,str(STUDY))
import bootstrap

def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def main():
 p=argparse.ArgumentParser();p.add_argument('--output',type=Path,required=True);p.add_argument('--rounds',type=int,default=7);p.add_argument('--ms',type=float,default=5);p.add_argument('--cpu',default='0');args=p.parse_args()
 bootstrap.rust_flags(os.environ);out=args.output.resolve();assert not out.exists();out.mkdir(parents=True)
 env=os.environ.copy();env.update(MERGE_ROUNDS=str(args.rounds),MERGE_MS=str(args.ms),CARGO_INCREMENTAL='0',CARGO_TARGET_DIR=str(STUDY/'target'))
 meta={'status':'running','started_utc':datetime.datetime.now(datetime.timezone.utc).isoformat(),'histogram_commit':bootstrap.IOP_REV,'arguments':{k:str(v) if isinstance(v,Path) else v for k,v in vars(args).items()},'compiler':subprocess.check_output(['rustc','-Vv'],text=True),'cpu':subprocess.check_output(['lscpu'],text=True),'environment':{k:env.get(k) for k in ['RUSTFLAGS','CARGO_INCREMENTAL']}}
 def save():(out/'metadata.json').write_text(json.dumps(meta,indent=2)+'\n')
 save()
 try:
  bootstrap.main()
  for cmd in [['cargo','test','--locked','--offline'],['cargo','build','--release','--locked','--offline']]:subprocess.run(cmd,cwd=ROOT,env=env,check=True)
  files=[ROOT/'Cargo.toml',ROOT/'Cargo.lock',ROOT/'run.py',*sorted((ROOT/'src').glob('*.rs'))]
  meta['source_sha256']={str(x.relative_to(ROOT)):sha(x) for x in files}
  for x in files:
   dest=out/'source-at-run'/x.relative_to(ROOT);dest.parent.mkdir(exist_ok=True,parents=True);shutil.copy2(x,dest)
  meta['dependencies_sha256']={str(x.relative_to(STUDY)):sha(x) for x in [*sorted((STUDY/'src').glob('*.rs')),STUDY/'Cargo.toml',STUDY/'Cargo.lock',STUDY/'vendor/iop-current/src/standard.rs']}
  for name,h in meta['dependencies_sha256'].items():
   dest=out/'dependency-snapshot'/name;dest.parent.mkdir(exist_ok=True,parents=True);shutil.copy2(STUDY/name,dest)
  binary=STUDY/'target/release/histogram-merge-study';meta['binary_sha256']=sha(binary);save()
  for mode,file in [('census','census.csv'),('bench','timing.csv')]:
   with (out/file).open('w') as f:subprocess.run(['taskset','-c',args.cpu,str(binary),mode],cwd=ROOT,env=env,stdout=f,check=True)
  assert all(sha(ROOT/n)==h for n,h in meta['source_sha256'].items())
  assert all(sha(STUDY/n)==h for n,h in meta['dependencies_sha256'].items())
  meta['raw_sha256']={n:sha(out/n) for n in ['census.csv','timing.csv']};meta['status']='complete';meta['finished_utc']=datetime.datetime.now(datetime.timezone.utc).isoformat();save()
 except BaseException:meta['status']='failed';save();raise
 print(out)
if __name__=='__main__':main()
