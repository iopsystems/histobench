/* Observable Plot views over validated study CSV summaries. No remote requests. */
(() => {
  'use strict';
  const D = JSON.parse(document.getElementById('study-data').textContent);
  // Rezolus viewer hues: blue, orange, teal, pink, amber, green, purple, red, grey (see palette.py)
  const T = ['#2563eb','#ea580c','#0d9488','#db2777','#a16207','#16a34a','#7c3aed','#dc2626','#6b7280'];
  const tint = color => '#'+[1,3,5].map(i => Math.round(parseInt(color.slice(i,i+2),16)*.72+255*.28).toString(16).padStart(2,'0')).join('');
  const labels = {
    h2_u64:'h2histogram u64',hdr_u64:'HDR u64 (batch)',
    openhistogram:'OpenHistogram',openhistogram_fast:'OpenHistogram fast index',
    otel_matched:'OTel SDK matched',otel_default160:'OTel SDK adaptive 160',otel_adaptive:'OTel SDK adaptive 160',
    otel_matched_export:'OTel matched export',otel_adaptive_export:'OTel adaptive export',
    otel_matched_series:'OTel matched (series)',otel_adaptive_series:'OTel adaptive (series)',
    shared_otel:'Shared OTel instrument',mutex_oh:'Locked OpenHistogram',immutable_otel_export:'Immutable OTel export',immutable_oh:'Immutable OpenHistogram',
    coarse10pct:'10% ceiling (unequal resolution)',gp7:'1/128 ceiling',gp10:'1/1024 ceiling',adaptive160:'Adaptive 160 · precision follows data span',
    native_query5:'Native five quantiles',collect_snapshot:'Cumulative export',offline_adapter_query5:'Offline adapter: five quantiles',merge8_fresh:'Fresh eight-window merge',
    dds_dense:'DDSketch canonical dense', dds_sparse:'DDSketch canonical sparse',
    mutex_dds_dense:'Locked DDSketch dense', mutex_dds_sparse:'Locked DDSketch sparse',
    immutable_dds_dense:'Immutable DDSketch dense', immutable_dds_sparse:'Immutable DDSketch sparse',
    nnz:'Input occupancy (IOP/HDR buckets)',
    iop_dense64:'histogram dense u64', iop_dense32:'histogram dense u32',
    hdr_release:'HDR 7.6.0 dense', hdr_release_batch:'HDR 7.6.0 dense, batch API', hdr_pr_dense:'HDR candidate dense', hdr_pr_batch:'HDR candidate dense, batch API', hdr_packed:'HDR candidate packed',
    iop_sparse64:'histogram sparse u64', iop_cumulative64:'histogram cumulative u64', iop_cumulative32:'histogram cumulative u32',
    cumulative64_map:'u64 · map', cumulative64_scalar:'u64 · scalar', cumulative64_buffer:'u64 · buffer',
    cumulative32_map:'u32 · map', cumulative32_scalar:'u32 · scalar', cumulative32_buffer:'u32 · buffer',
    local_iop:'Per-writer local', atomic_shared:'Shared atomic', atomic_sharded:'Sharded atomic',
    mutex_iop:'Locked histogram', mutex_hdr:'Locked HDR', mutex_packed:'Locked packed HDR', immutable_cumulative32:'Immutable cumulative u32',
    left_fold:'Sequential merge', balanced:'Balanced merge', dense_adapter:'Dense adapter', query_only:'Read premerged output',
    direct_downsample:'Direct cumulative', dense_downsample:'Dense adapter',
    record_fresh:'Fresh recording', record_existing:'Existing recording', query1:'One quantile', query5:'Five quantiles',
    shared8:'8 shared buckets', shared2048:'2,048 shared buckets', shifted2048:'Growing bucket union',
    sparse64:'Sparse u64', sparse32:'Sparse u32', cumulative64:'Cumulative u64', cumulative32:'Cumulative u32',
    uniform:'Uniform routing', hot90:'90% to one histogram', constant:'Constant', lognormal:'Lognormal', log_uniform:'Log-uniform',
    input_baseline:'Retained inputs', retain:'Before compaction', compact:'After compaction', build:'Build snapshot', compact_only:'Compact retained snapshot', build_compact:'Build + compact',
  };
  const colors = {
    h2_u64:T[0],hdr_u64:T[1],openhistogram:T[7],openhistogram_fast:tint(T[7]),otel_matched:T[6],otel_default160:tint(T[6]),otel_adaptive:tint(T[6]),
    otel_matched_export:T[6],otel_adaptive_export:tint(T[6]),otel_matched_series:T[6],otel_adaptive_series:tint(T[6]),
    shared_otel:T[6],immutable_otel_export:T[6],mutex_oh:T[7],immutable_oh:T[7],
    dds_dense:T[3],dds_sparse:tint(T[3]),mutex_dds_dense:T[3],mutex_dds_sparse:tint(T[3]),immutable_dds_dense:T[3],immutable_dds_sparse:tint(T[3]),
    iop_dense64:T[0],iop_dense32:tint(T[0]),hdr_release:T[1],hdr_pr_dense:tint(T[1]),hdr_release_batch:T[1],hdr_pr_batch:tint(T[1]),hdr_packed:T[4],
    iop_sparse64:T[2],iop_cumulative64:T[5],iop_cumulative32:tint(T[5]),
    cumulative64_map:T[0],cumulative64_scalar:T[2],cumulative64_buffer:T[5],
    cumulative32_map:tint(T[0]),cumulative32_scalar:tint(T[2]),cumulative32_buffer:tint(T[5]),
    left_fold:T[0],balanced:T[2],dense_adapter:T[1],query_only:T[4],direct_downsample:T[0],dense_downsample:T[1],
    input_baseline:T[8],retain:T[0],compact:T[2],immutable_cumulative32:T[5],
    local_iop:T[0],atomic_shared:T[2],atomic_sharded:tint(T[2]),mutex_iop:T[5],mutex_hdr:T[1],mutex_packed:T[4],
  };
  const label = x => labels[x] || String(x).replaceAll('_',' ');
  const fmt = x => Number(x).toLocaleString('en-US',{maximumSignificantDigits:6});
  const revision = document.getElementById('revision');
  const host = D.metadata.cpu.match(/Model name:\s+([^\n]+)/)?.[1] || D.metadata.platform;
  if (revision) revision.textContent = `Measured histogram ${D.metadata.dependencies.histogram.slice(0,12)} · ${D.metadata.histogram_source_status || 'pinned development revision'} · ${D.metadata.started_utc.slice(0,10)} · ${host}`;
  const shape = {key:'shape',label:'Distribution',initial:'lognormal'};
  const gp = {key:'gp',label:'Grouping power',initial:'10'};
  const width = {key:'width',label:'Counters',initial:'u64'};
  const plots = [];
  const op = operations => d => operations.includes(d.operation);
  const ns = (d,s) => Number(d.median ?? d.median_ns) / (s.unitFactor || 1);
  const byImpl = d => d.implementation;
  function panel(spec) {
    const base = D[spec.data].filter(spec.where || (()=>true));
    const section = document.getElementById(spec.groupId);
    const article = document.createElement('article'); article.className='panel'; article.id=spec.id;
    article.innerHTML='<h3></h3><p class="note"></p><div class="controls"></div><div class="plot-wrap"></div><div class="actions"></div><details><summary>View data table</summary><div class="table-wrap"></div></details>';
    article.querySelector('h3').textContent=spec.title; article.querySelector('.note').textContent=spec.note;
    section.append(article);
    const controls=article.querySelector('.controls'), wrap=article.querySelector('.plot-wrap');
    const state={unitFactor:spec.factor || 1,scale:spec.scale || 'log',metric:spec.metricKey};
    const direction=['writers','readers'].includes(spec.groupId)?'Higher is better':'Lower is better';
    function select(key,title,values,initial,display=label) {
      const l=document.createElement('label');l.textContent=title;
      const el=document.createElement('select');el.dataset.key=key;el.setAttribute('aria-label',title);
      for(const v of values){const o=document.createElement('option');o.value=v;o.textContent=display(v);el.append(o);}
      el.value=values.includes(String(initial))?initial:values[0];state[key]=el.value;
      el.addEventListener('change',()=>{state[key]=el.value;draw();});l.append(el);controls.append(l);
    }
    select('scale',spec.type==='line'?'Value axis':'Cost axis',['linear','log','symlog'],state.scale,v=>({linear:'Linear',log:'Logarithmic',symlog:'Symmetric log (includes zero)'})[v]);
    let shown=[], plot;
    const actions=article.querySelector('.actions');
    const count=document.createElement('span');count.setAttribute('aria-live','polite');actions.append(count);
    const download=(name,content,type)=>{const a=document.createElement('a'),url=URL.createObjectURL(new Blob([content],{type}));a.href=url;a.download=name;a.click();setTimeout(()=>URL.revokeObjectURL(url),1000);};
    function button(text,fn){const b=document.createElement('button');b.type='button';b.textContent=text;b.addEventListener('click',fn);actions.append(b);}
    button('Export CSV',()=>{
      if(!shown.length)return;
      const rows=shown.map(d=>({display_series:d.series,display_value:d.value,display_unit:unit(),display_ci95_low:d.lo ?? '',display_ci95_high:d.hi ?? '',...d.raw}));
      const keys=Object.keys(rows[0]);const quote=v=>'"'+String(v).replaceAll('"','""')+'"';
      download(spec.id+'.csv',[keys,...rows.map(r=>keys.map(k=>r[k]))].map(r=>r.map(quote).join(',')).join('\n'),'text/csv');
    });
    button('Export SVG',()=>{
      const svg=wrap.querySelector('svg[viewBox]');if(!svg)return;
      const copy=svg.cloneNode(true);copy.querySelectorAll('[aria-label="tip"]').forEach(n=>n.remove());
      const w=Number(copy.getAttribute('width')),h=Number(copy.getAttribute('height'));
      const series=[...new Map(shown.map(d=>[d.series,d.color])).entries()];
      copy.setAttribute('height',h+32+series.length*18);copy.setAttribute('viewBox',`0 0 ${w} ${h+32+series.length*18}`);
      copy.setAttribute('xmlns','http://www.w3.org/2000/svg');copy.style.font='12px system-ui,sans-serif';copy.style.background='white';
      for(const [i,[text,color]] of series.entries()){
        const t=document.createElementNS('http://www.w3.org/2000/svg','text');t.setAttribute('x',20);t.setAttribute('y',h+22+i*18);t.setAttribute('fill',color);t.textContent='● '+text;copy.append(t);
      }
      download(spec.id+'.svg',new XMLSerializer().serializeToString(copy),'image/svg+xml');
    });
    function unit(){return spec.metric?spec.metric[state.metric].unit:spec.unit;}
    function tooltip(d){
      const extra=Object.entries(d.raw).filter(([k])=>['profile','storage','gp','max_power','shape','samples','bank','reports','queries','occupied','nnz','count_per_bucket','writers','readers','windows','width','mode','blocks'].includes(k)).map(([k,v])=>`${label(k)}: ${label(v)}`).join('\n');
      return `${d.series}\n${fmt(d.value)} ${unit()}${d.lo===undefined?'':`\n95% interval: ${fmt(d.lo)}–${fmt(d.hi)} ${unit()}`}\n${extra}`;
    }
    function draw(){
      const selected=base.filter(d=>(spec.filters||[]).every(f=>d[f.key]===state[f.key])&&(!spec.metric?.[state.metric]?.where||spec.metric[state.metric].where(d)));
      shown=selected.map(d=>{
        const key=(spec.metric?.[state.metric]?.series || spec.series || byImpl)(d), value=spec.metric?spec.metric[state.metric].value(d):(spec.value || ns)(d,state);
        const lo=spec.ci===false?undefined:Number(d.bootstrap95_low)/state.unitFactor;
        const hi=spec.ci===false?undefined:Number(d.bootstrap95_high)/state.unitFactor;
        return {raw:d,key,series:label(key),color:spec.palette?.[key] || colors[key] || T[0],value,
          lo:Number.isFinite(lo)?lo:undefined,hi:Number.isFinite(hi)?hi:undefined,
          x:spec.x?Number(d[spec.x]):undefined,facet:spec.facet?spec.facet(d):'All cases',facetRow:spec.facetRow?spec.facetRow(d):'All counters'};
      });
      const visible=shown.filter(d=>state.scale!=='log'||d.value>0);
      count.textContent=`${shown.length} measured cases${visible.length<shown.length?` · ${shown.length-visible.length} zeros omitted on log axis; select linear or symmetric log`:''}`;
      wrap.replaceChildren();
      if(!visible.length){
        const guide=document.createElement('p');guide.className='reading-guide';guide.textContent=direction;
        guide.style.cssText='font:500 12px system-ui;color:#626970;margin:0 0 16px';
        wrap.append(guide,document.createTextNode('No positive values on this scale. Choose linear to include zero.'));renderTable();return;
      }
      const facets=[...new Set(visible.map(d=>d.facet))],facetRows=[...new Set(visible.map(d=>d.facetRow))].sort((a,b)=>a.localeCompare(b,'en',{numeric:true}));
      const domain=[...new Set(visible.map(d=>d.series))];
      const rightMargin=spec.facetRow?Math.max(45,...facetRows.map(s=>s.length*7+20)):35;
      const minimum=(spec.type==='line'?80:190)+rightMargin+Math.max(1,facets.length)*260;
      const w=Math.max(minimum,wrap.clientWidth), height=(spec.height || (spec.type==='line'?300:Math.max(220,domain.length*29+95)))*facetRows.length;
      const common={...(spec.facet?{fx:'facet'}:{}),...(spec.facetRow?{fy:'facetRow'}:{})};
      const intervals=visible.filter(d=>d.lo!==undefined&&d.hi!==undefined&&(state.scale!=='log'||d.lo>0));
      const options={width:w,height:height+30,marginLeft:spec.type==='line'?75:190,marginRight:rightMargin,marginBottom:55,marginTop:60,
        style:{background:'white',color:'#626c74',fontFamily:'system-ui,sans-serif',fontSize:12},
        fx:spec.facet?{label:null,domain:facets}:undefined,fy:spec.facetRow?{label:null,domain:facetRows}:undefined,
        color:{domain,range:domain.map(s=>visible.find(d=>d.series===s).color),legend:spec.type==='line'},
      };
      if(spec.type==='line'){
        // CSV case order can be lexical (1, 1024, 64). Sort numeric X values
        // before Plot connects points within each series/facet. Keep source rows
        // and table/export order unchanged.
        const lineData=visible.slice().sort((a,b)=>a.x-b.x);
        options.x={type:spec.xScale || 'log',base:2,label:spec.xLabel,ticks:[...new Set(visible.map(d=>d.x))].sort((a,b)=>a-b),tickFormat:fmt};
        options.y={type:state.scale,label:unit(),grid:true,zero:state.scale==='linear'};
        options.marks=[Plot.frame({stroke:'#e1e6e9'}),Plot.ruleX(intervals,{...common,x:'x',y1:'lo',y2:'hi',stroke:'#a5afb6'}),Plot.lineY(lineData,{...common,x:'x',y:'value',stroke:'series',strokeWidth:1.7}),Plot.dot(visible,{...common,x:'x',y:'value',fill:'series',r:4,tip:{lineHeight:1.35,lineWidth:28},title:tooltip})];
      }else{
        options.x={type:state.scale,label:unit(),grid:true,zero:state.scale==='linear'};options.y={label:null,domain};
        options.marks=[Plot.frame({stroke:'#e1e6e9'}),Plot.ruleY(intervals,{...common,y:'series',x1:'lo',x2:'hi',stroke:'#a5afb6',strokeWidth:1.5}),Plot.dot(visible,{...common,y:'series',x:'value',fill:'series',r:5,tip:{lineHeight:1.35,lineWidth:28},title:tooltip})];
      }
      plot=Plot.plot(options);
      const svg=plot.matches('svg')?plot:plot.querySelector('svg[viewBox]');
      const guide=document.createElementNS('http://www.w3.org/2000/svg','text');
      guide.setAttribute('class','reading-guide');guide.setAttribute('x',12);guide.setAttribute('text-anchor','start');guide.setAttribute('y',17);
      guide.setAttribute('fill','#626970');guide.setAttribute('font-size',12);guide.setAttribute('font-weight',500);
      guide.textContent=direction;
      svg.append(guide);wrap.append(plot);article.dataset.cases=String(shown.length);renderTable();
    }
    function renderTable(){
      const target=article.querySelector('.table-wrap');target.replaceChildren();
      const table=document.createElement('table'),head=document.createElement('thead'),tr=document.createElement('tr');
      for(const title of ['Series',unit(),'95% low','95% high','Scenario']){const th=document.createElement('th');th.textContent=title;tr.append(th);}head.append(tr);table.append(head);
      const body=document.createElement('tbody');
      for(const d of shown){const row=document.createElement('tr');for(const text of [d.series,fmt(d.value),d.lo===undefined?'—':fmt(d.lo),d.hi===undefined?'—':fmt(d.hi),tooltip(d).split('\n').slice(d.lo===undefined?2:3).join(' · ')]){const td=document.createElement('td');td.textContent=text;row.append(td);}body.append(row);}
      table.append(body);target.append(table);
    }
    draw();plots.push(draw);
  }
  const specs=[
    {id:'recording',phase:'update',title:'Recording observations',data:'operations',where:op(['record_fresh','record_existing']),filters:[gp,shape],facet:d=>label(d.operation),unit:'ns / record',note:'One observation per record call. Fresh means previously empty buckets; existing starts after one pass. Construction is excluded; dynamic DDS store growth during insertion is timed. Lower is faster.'},
    {id:'banks',phase:'update',title:'One hot histogram or many?',data:'operations',where:op(['bank_record']),filters:[gp],facet:d=>label(d.shape),unit:'ns / record',type:'line',x:'bank',xLabel:'Histograms in bank',note:'Banks of 1, 64, or 1,024 histograms; compare uniform routing with 90% of writes directed to one histogram. This is a synthetic cardinality/cache scenario.'},
    {id:'writers',phase:'update',title:'Writer ownership and contention',data:'architecture',where:d=>d.metric==='writes_per_s'&&d.readers==='0',filters:[{key:'gp',label:'Grouping power',initial:'7'},shape],facet:d=>`${d.bank} histogram${d.bank==='1'?'':'s'}`,series:d=>d.strategy,type:'line',x:'writers',xScale:'linear',xLabel:'Concurrent writers',factor:1e6,unit:'million writes / second',note:'Higher is faster. These are alternative thread architectures, not interchangeable library APIs. The shared OTel instrument is synchronized by the SDK; OpenHistogram appears only at gp4. Per-writer local results exclude handoff and merge. No concurrent readers in these trials.'},
    {id:'recorder-memory',phase:'update',title:'Recorder memory as occupancy grows',data:'memory',where:d=>d.shape==='occupancy'&&d.count_per_bucket==='1'&&['iop_dense64','iop_dense32','hdr_release','hdr_pr_dense','hdr_packed','dds_dense','dds_sparse','otel_matched','openhistogram','openhistogram_fast'].includes(d.implementation),filters:[gp],type:'line',x:'nnz',xScale:'symlog',xLabel:'Input occupancy (IOP/HDR buckets)',ci:false,scale:'symlog',metric:{retained:{label:'Retained requested',unit:'KiB / histogram',value:d=>(+d.object_bytes + +d.retained_heap_bytes)/1024},peak:{label:'Construction peak',unit:'KiB / histogram',value:d=>(+d.object_bytes + +d.peak_heap_bytes)/1024}},note:'One count per occupied IOP/HDR input bucket, using identical values. DDS native occupied bins may differ. Retained values include the native object plus requested heap capacity. Construction peak is measured separately; these are not RSS or cache-miss measurements.'},
    {id:'native-report',phase:'report',title:'Native reporting APIs',data:'operations',where:op(['query1','query5']),filters:[gp,shape],facet:d=>label(d.operation),factor:1000,unit:'µs / report',note:'Queries over already populated histograms. Histogram maps include total/min/max; HDR scalars and DDS floating representatives have different output contracts. DDS uses round_ties_even(q*(N−1)); IOP/HDR use nearest rank. DDS α=2^-gp matches the error budget, not bin boundaries. Treat this as native API cost, not an equal-output API speedup.'},
    {id:'query-apis',phase:'report',title:'Current cumulative query choices',data:'operations',where:op(['query_buckets1','query_buckets5']),filters:[{key:'operation',label:'Request',initial:'query_buckets5',display:v=>v==='query_buckets5'?'Five quantiles':'One quantile'},shape],facet:d=>d.bank==='1'?'Hot snapshot':'Rotate 2,048 snapshots',unit:'ns / report',note:'Map, scalar, and caller-buffer paths normalize the same ordered bucket outputs. Requests vary; snapshot construction is excluded. The map also provides metadata.'},
    {id:'query-allocation',phase:'report',title:'Allocations during cumulative queries',data:'queryMemory',filters:[{key:'queries',label:'Quantiles',initial:'5'},shape],ci:false,scale:'linear',metric:{calls:{label:'Allocation calls',unit:'allocation calls / report',value:d=>+d.query_alloc_calls},peak:{label:'Peak live query heap',unit:'bytes / report',value:d=>+d.query_peak_heap_bytes}},note:'Allocation-instrumented runs separate query allocation cost from timing. The caller-buffer and scalar paths can avoid per-query heap allocation.'},
    {id:'snapshot-build',phase:'report',title:'Build a reporting snapshot',data:'operations',where:op(['snapshot_build']),filters:[gp,shape],factor:1000,unit:'µs / snapshot',note:'Conversion from the populated recorder to the target representation, including output destruction. Recording is outside the timed region.'},
    {id:'retention',phase:'report',title:'Compact snapshots for retention',data:'retention',series:d=>d.compact==='True'?'compact':'retain',facet:d=>label(d.kind),type:'line',x:'occupied',xScale:'symlog',xLabel:'Occupied buckets',ci:false,scale:'symlog',metric:{retained:{label:'Requested capacity',unit:'KiB / retained snapshot',value:d=>(+d.object_bytes + +d.retained_requested)/1024},usable:{label:'Allocator usable bytes',unit:'KiB / retained snapshot',value:d=>(+d.object_bytes + +d.retained_usable)/1024}},note:'Opt-in shrink_to_fit releases spare vector capacity. Includes object bytes. Requested capacity and glibc usable bytes are distinct; see the full report for fresh-process RSS trials.'},
    {id:'merge',phase:'analytics',title:'Merge windows, then read',data:'analytics',where:d=>['left_fold','balanced','dense_adapter','query_only'].includes(d.method),filters:[{key:'reports',label:'Reports after merge',initial:'0'}],series:d=>d.method,facet:d=>label(d.shape),facetRow:d=>d.width,type:'line',x:'windows',xLabel:'Input windows',factor:1000,unit:'µs / operation',note:'Inputs are already retained. Merge strategies produce owned cumulative outputs; allocation and destruction are timed. Each subsequent report requests five buckets. Query-only reads a premerged output and excludes merging.'},
    {id:'merge-memory',phase:'analytics',title:'Memory during aggregation',data:'analyticsMemory',where:d=>['left_fold','balanced','dense_adapter'].includes(d.method),series:d=>d.method,facet:d=>label(d.shape),facetRow:d=>d.width,type:'line',x:'windows',xLabel:'Input windows',ci:false,metric:{peak:{label:'Peak requested heap',unit:'requested heap KiB',value:d=>+d.peak_requested/1024},inputs:{label:'Retained input baseline',unit:'requested heap KiB',value:d=>+d.input_requested/1024,where:d=>d.method==='left_fold',series:()=> 'input_baseline'}},note:'Peak includes retained input vectors/objects, output heap, and live intermediate allocations. The separate retained-input baseline uses the common input storage measured for sequential merge. Stack objects and allocator-internal realloc overlap are excluded; this is not RSS.'},
    {id:'downsample',phase:'analytics',title:'Reduce precision for later analysis',data:'analytics',where:d=>['direct_downsample','dense_downsample'].includes(d.method),filters:[{key:'shape',label:'Occupancy',initial:'shared2048'}],series:d=>d.method,facet:d=>d.width,factor:1000,unit:'µs / downsampled snapshot',note:'gp10 → gp7. Direct cumulative downsampling versus replay through a dense accumulator. Both produce cumulative output. Input construction is excluded; output destruction is timed.'},
    {id:'readers',phase:'analytics',title:'Read-only fan-out',data:'architecture',where:d=>d.metric==='reads_per_s'&&d.writers==='0',filters:[{key:'gp',label:'Grouping power',initial:'7'},shape],series:d=>d.strategy,facet:d=>`${d.bank} snapshot${d.bank==='1'?'':'s'}`,type:'line',x:'readers',xScale:'linear',xLabel:'Concurrent readers',factor:1e6,unit:'million reports / second',note:'Shared immutable cumulative u32, canonical DDSketch, OTel export and OpenHistogram representations with no writers. OpenHistogram appears only at gp4. Native result contracts differ. Higher is faster. This is a separate read-only phase; it does not measure live writer/reader interference.'},
  ];
  // Expand measured scenario combinations into sections and facet rows.
  // Only presentation controls remain; no unmeasured Cartesian cells are added.
  const expanded=[];
  for(const spec of specs){
    const base=D[spec.data].filter(spec.where || (()=>true));
    const filters=[...(spec.filters || [])];
    const rowFilter=spec.facetRow?null:filters.shift();
    const combinations=[...new Map(base.map(d=>{const values=filters.map(f=>d[f.key]);return [JSON.stringify(values),values];})).values()];
    combinations.sort((a,b)=>a.join('/').localeCompare(b.join('/'),'en',{numeric:true}));
    const metrics=spec.metric?Object.keys(spec.metric):[undefined];
    let index=0;
    for(const values of combinations)for(const metricKey of metrics){
      const context=filters.map((f,i)=>`${f.label}: ${(f.display || label)(values[i])}`);
      if(metricKey)context.push(spec.metric[metricKey].label);
      const view={...spec,groupId:spec.id,id:`${spec.id}--${++index}`,filters:[],metricKey,
        title:spec.title+(context.length?' · '+context.join(' · '):''),
        where:d=>(spec.where || (()=>true))(d)&&filters.every((f,i)=>d[f.key]===values[i]),
        facetRow:rowFilter?d=>`${rowFilter.label}: ${(rowFilter.display || label)(d[rowFilter.key])}`:spec.facetRow};
      expanded.push(view);
      try{panel(view);}catch(error){console.error(view.id,error);const p=document.createElement('p');p.className='error';p.textContent=`Unable to render ${view.title}: ${error.message}`;document.getElementById(spec.id).append(p);}
    }
  }
  let resize;window.addEventListener('resize',()=>{clearTimeout(resize);resize=setTimeout(()=>plots.forEach(draw=>draw()),150);});
  window.histogramStudy={groups:specs.length,panels:expanded.length,data:D};
})();
