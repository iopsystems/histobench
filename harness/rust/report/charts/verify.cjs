const {chromium}=require(process.env.PLAYWRIGHT_MODULE || 'playwright');const path=require('node:path');const {pathToFileURL}=require('node:url');const assert=require('node:assert/strict');const fs=require('node:fs');
(async()=>{
 const [results,root]=process.argv.slice(2).map(p=>path.resolve(p));
 const shots=fs.mkdtempSync(path.join(require('node:os').tmpdir(),'histobench-page-'));
 const browser=await chromium.launch({headless:true,args:['--no-sandbox'],...(process.env.CHROMIUM_PATH?{executablePath:process.env.CHROMIUM_PATH}:{})});
 const context=await browser.newContext({viewport:{width:1440,height:1050},offline:true,acceptDownloads:true});
 const page=await context.newPage();const errors=[],requests=[];
 page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text());});page.on('request',r=>{if(r.url().startsWith('http'))requests.push(r.url());});
 await page.goto(pathToFileURL(path.join(root,'report.html')).href);
 assert.deepEqual(errors,[]);assert.deepEqual(requests,[]);
 const groups=13,panels=38;
 assert.equal(await page.locator('.chart-group').count(),groups);
 assert.equal(await page.locator('.panel').count(),panels);
 assert.equal(await page.locator('.panel .plot-wrap svg[viewBox]').count(),panels);
 // Native merges remain an explicit static 2×2 figure beside the interactive
 // transformation matrix. Both operations must cover the same measured cells.
 const nativeMerge=page.locator('figure[data-chart="09-merge"]');
 assert.equal(await nativeMerge.count(),1);
 assert.equal(await nativeMerge.locator('svg').count(),1);
 assert.match(await nativeMerge.textContent(),/Merge only/);
 assert.match(await nativeMerge.textContent(),/Merge \+ native five-quantile report/);
 const nativeRows=await page.evaluate(()=>window.histogramStudy.data.operations.filter(d=>['analytics_merge8','analytics_merge8_report'].includes(d.operation)));
 const mergeKeys=operation=>nativeRows.filter(d=>d.operation===operation).map(d=>[d.implementation,d.shape,d.gp,d.samples].join('|')).sort();
 assert.deepEqual(mergeKeys('analytics_merge8'),mergeKeys('analytics_merge8_report'));
 assert.deepEqual([...new Set(nativeRows.map(d=>d.implementation))].sort(),['dds_dense','dds_sparse','hdr_release','iop_dense32','iop_dense64','iop_sparse64','openhistogram','openhistogram_fast']);
 for(const row of nativeRows){assert.equal(+row.samples,4096);assert.equal(+row.reports,row.operation==='analytics_merge8'?0:1);}
 if(fs.existsSync(path.join(results,'merge','metadata.json'))){
  assert.equal(await page.locator('h3#checked-dense-merge').count(),1);
  const mergeCsvRows=name=>fs.readFileSync(path.join(results,'merge',name),'utf8').trim().split('\n').length-1;
  assert.equal(mergeCsvRows('summary.csv'),624);
  assert.equal(mergeCsvRows('timing.csv'),4368);
  assert.equal(mergeCsvRows('census.csv'),48);
  assert.equal(await page.locator('figure[data-chart^="merge/"]').count(),6);

  for(const phase of ['kernel','fresh_merge','prepare'])for(const width of ['u64','u32']){
   const figure=page.locator('figure[data-chart="merge/'+phase+'-'+width+'"]');
   assert.equal(await figure.locator('svg').count(),1);
   assert.match(await figure.textContent(),/Lower is better/);
  }
 }


 const supplements=['owned-merge'];
 let supplementalFigures=0;
 for(const name of supplements){
  const folder=path.join(root,name,'figures');
  if(!fs.existsSync(folder))continue;
  const names=fs.readdirSync(folder).filter(n=>n.endsWith('.svg'));
  supplementalFigures+=names.length;
  for(const filename of names){
   const figure=page.locator('figure[data-chart="'+name+'/'+filename.slice(0,-4)+'"]');
   assert.equal(await figure.count(),1);
   assert.match(await figure.textContent(),/Lower is better/);
  }
 }

 async function assertGuides(){
  for(const panel of await page.locator('.panel').all()){
   const id=await panel.getAttribute('id'),guide=panel.locator('svg[viewBox] .reading-guide');
   assert.equal(await guide.count(),1,id);
   assert.equal(await guide.textContent(),/^(writers|readers)--/.test(id)?'Higher is better':'Lower is better');
   assert.ok(await guide.evaluate(el=>{const b=el.getBBox(),svg=el.ownerSVGElement.viewBox.baseVal;return b.x>=0&&b.y>=0&&b.x+b.width<svg.width&&b.y+b.height<40;}),id+' top-left guide must fit');
  }
 }
 await assertGuides();
 assert.equal(await page.locator('select:not([data-key="scale"])').count(),0);
 for(const phase of ['update','report','analytics'])assert.equal(await page.locator('h2#'+phase).count(),1);
 // Every table of TABLES.md is on the page, cell for cell.
 const cells=line=>line.split('|').slice(1,-1).map(s=>s.trim()).join('\t');
 const wanted=fs.readFileSync(path.join(results,'TABLES.md'),'utf8').split('\n\n').filter(p=>p.startsWith('|')).map(p=>p.trim().split('\n').filter((_,i)=>i!==1).map(cells).join('\n'));
 const shownTables=await page.locator('main>.table table').evaluateAll(nodes=>nodes.map(t=>[...t.rows].map(r=>[...r.cells].map(c=>c.textContent.trim()).join('\t')).join('\n')));
 assert.deepEqual(shownTables,wanted);
 // Independently derive eligible rows for every former scenario selector.
 const expected=await page.evaluate(()=>{
  const d=window.histogramStudy.data,ops=names=>d.operations.filter(x=>names.includes(x.operation));
  const rowCount={recording:ops(['record_fresh','record_existing']).length,banks:ops(['bank_record']).length,
   writers:d.architecture.filter(x=>x.metric==='writes_per_s'&&x.readers==='0').length,
   'recorder-memory':2*d.memory.filter(x=>x.shape==='occupancy'&&x.count_per_bucket==='1'&&['iop_dense64','iop_dense32','hdr_release','hdr_pr_dense','hdr_packed','dds_dense','dds_sparse','otel_matched','openhistogram','openhistogram_fast'].includes(x.implementation)).length,
   'native-report':ops(['query1','query5']).length,'query-apis':ops(['query_buckets1','query_buckets5']).length,
   'query-allocation':2*d.queryMemory.length,'snapshot-build':ops(['snapshot_build']).length,retention:2*d.retention.length,
   merge:d.analytics.filter(x=>['left_fold','balanced','dense_adapter','query_only'].includes(x.method)).length,
   'merge-memory':d.analyticsMemory.filter(x=>['left_fold','balanced','dense_adapter'].includes(x.method)).length+d.analyticsMemory.filter(x=>x.method==='left_fold').length,
   downsample:d.analytics.filter(x=>['direct_downsample','dense_downsample'].includes(x.method)).length,
   readers:d.architecture.filter(x=>x.metric==='reads_per_s'&&x.writers==='0').length};
  return rowCount;
 });
 for(const [group,count] of Object.entries(expected))assert.equal(await page.locator(`#${group} tbody tr`).count(),count,group);
 const canonical=await page.evaluate(()=>window.histogramStudy.data.operations.some(d=>d.implementation==='dds_dense'));
 if(canonical){
  for(const group of ['recording','banks','recorder-memory','native-report']){
   const text=await page.locator('#'+group+' tbody').allTextContents();
   for(const store of ['dense','sparse'])assert.ok(text.join(' ').includes('DDSketch canonical '+store),group+' must show canonical '+store);
  }
  for(const group of ['writers','readers'])for(const store of ['dense','sparse'])assert.ok((await page.locator('#'+group+' tbody').allTextContents()).join(' ').includes('DDSketch '+store));
  assert.ok(!(await page.locator('#snapshot-build tbody').allTextContents()).join(' ').includes('DDSketch'));
 }
 const recording=page.locator('#recording .panel').first();
 const firstShape=await recording.locator('h3').textContent();
 const expectedRecording=await page.evaluate(s=>window.histogramStudy.data.operations.filter(d=>['record_fresh','record_existing'].includes(d.operation)&&s.includes('Distribution: '+({constant:'Constant',lognormal:'Lognormal',log_uniform:'Log-uniform'}[d.shape]||d.shape))).length,firstShape);
 assert.ok(expectedRecording>0);
 assert.equal(await recording.locator('g[aria-label="dot"] circle').count(),expectedRecording);
 assert.ok((await recording.locator('.plot-wrap').textContent()).includes('Grouping power: 7'));
 assert.ok((await recording.locator('.plot-wrap').textContent()).includes('Grouping power: 10'));
 const raw=await page.evaluate(()=>window.histogramStudy.data.operations.filter(d=>['record_fresh','record_existing'].includes(d.operation)).map(d=>+d.median).sort((a,b)=>a-b));
 const shown=(await page.locator('#recording tbody tr td:nth-child(2)').allTextContents()).map(v=>Number(v.replaceAll(',',''))).sort((a,b)=>a-b);
 assert.equal(shown.length,raw.length);shown.forEach((v,i)=>assert.ok(Math.abs(v-raw[i])<=Math.abs(raw[i])*0.00001));
 // Heap and retained-input metrics from the full report remain explicit.
 const peak=page.locator('#query-allocation .panel').filter({hasText:'Peak live query heap'});
 const expectedPeak=await page.evaluate(()=>window.histogramStudy.data.queryMemory.map(d=>+d.query_peak_heap_bytes).sort((a,b)=>a-b));
 assert.deepEqual((await peak.locator('tbody td:nth-child(2)').allTextContents()).map(v=>Number(v.replaceAll(',',''))).sort((a,b)=>a-b),expectedPeak);
 const baseline=page.locator('#merge-memory .panel').filter({hasText:'Retained input baseline'});
 const expectedInputs=await page.evaluate(()=>window.histogramStudy.data.analyticsMemory.filter(d=>d.method==='left_fold').map(d=>+d.input_requested/1024).sort((a,b)=>a-b));
 const shownInputs=(await baseline.locator('tbody td:nth-child(2)').allTextContents()).map(v=>Number(v.replaceAll(',',''))).sort((a,b)=>a-b);
 assert.equal(shownInputs.length,expectedInputs.length);shownInputs.forEach((v,i)=>assert.ok(Math.abs(v-expectedInputs[i])<=Math.abs(expectedInputs[i])*0.00001));
 assert.ok(await recording.locator('.plot-wrap svg[viewBox]').evaluate(svg=>{const outer=svg.getBoundingClientRect();return [...svg.querySelectorAll('text')].filter(t=>t.textContent.startsWith('Grouping power:')).every(t=>{const b=t.getBoundingClientRect();return b.left>=outer.left-1&&b.right<=outer.right+1;});}),'Facet row labels must fit inside exported SVG');
 // Inspect actual SVG vertices, not merely the source sort expression.
 async function assertNumericLineOrder(scope){
  const result=await scope.locator('.plot-wrap g[aria-label="line"] path').evaluateAll(paths=>({count:paths.length,bad:paths.flatMap(p=>{const xs=[...p.getAttribute('d').matchAll(/[ML]([-\d.eE+]+),([-\d.eE+]+)/g)].map(m=>+m[1]);return !xs.length||xs.some((x,i)=>i&&x<xs[i-1]-.001)?[p.closest('.panel').id]:[]})}));
  assert.deepEqual(result.bad,[],'Every line must connect points in increasing numeric X order');return result.count;
 }
 const linePaths=await assertNumericLineOrder(page);assert.ok(linePaths>0);
 let changes=0;
 for(const select of await page.locator('.controls select').all()){
  const initial=await select.inputValue();for(const value of ['linear','log','symlog']){await select.selectOption(value);changes++;assert.deepEqual(errors,[]);await assertNumericLineOrder(select.locator('xpath=ancestor::article[1]'));assert.equal(await select.locator('xpath=ancestor::article[1]').locator('.reading-guide').count(),1);}await select.selectOption(initial);
 }
 await recording.locator('g[aria-label="dot"] circle').first().hover();await page.waitForTimeout(100);
 const tip=await recording.locator('g[aria-label="tip"]').allTextContents();assert.ok(tip.join(' ').includes('95% interval'));assert.ok(tip.join(' ').includes('ns / record'));
 await recording.screenshot({path:path.join(shots,'facets.png')});
 const native=page.locator('#native-report .panel').first();const pending=page.waitForEvent('download');await native.getByRole('button',{name:'Export CSV'}).click();const csv=await pending;
 const rows=await page.evaluate(text=>d3.csvParse(text),fs.readFileSync(await csv.path(),'utf8'));
 assert.deepEqual([...new Set(rows.map(r=>r.gp))].sort(),['10','4','7']);
 for(const row of rows){assert.equal(row.display_unit,'µs / report');assert.equal(row.unit,'ns/report');assert.ok(Math.abs(+row.display_value*1000-+row.median)<0.000001);}
 const banks=page.locator('#banks .panel').first();const svgPending=page.waitForEvent('download');await banks.getByRole('button',{name:'Export SVG'}).click();const svg=await svgPending;const svgText=fs.readFileSync(await svg.path(),'utf8');assert.ok(svgText.includes('Grouping power: 7'));assert.ok(svgText.includes('Grouping power: 10'));assert.ok(svgText.includes('HDR candidate packed'));assert.ok(svgText.includes('Lower is better'));
 await page.setViewportSize({width:390,height:844});await page.waitForTimeout(300);assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=window.innerWidth),true);assert.deepEqual(errors,[]);
 await page.evaluate(()=>window.scrollTo({top:0,behavior:'instant'}));await page.screenshot({path:path.join(shots,'mobile.png')});
 // Reorder every input array to exercise concurrency/occupancy as well as
 // the naturally out-of-order bank/window fixtures without changing values.
 const permuted=fs.readFileSync(path.join(root,'report.html'),'utf8').replace(/(<script id="study-data" type="application\/json">)([\s\S]*?)(<\/script>)/,(_,start,json,end)=>{const data=JSON.parse(json);for(const value of Object.values(data))if(Array.isArray(value))value.reverse();return start+JSON.stringify(data).replaceAll('<','\\u003c')+end;});
 const reordered=await context.newPage();reordered.on('pageerror',e=>errors.push(e.message));await reordered.setContent(permuted);assert.equal(await assertNumericLineOrder(reordered),linePaths);await reordered.close();
 const noJs=await browser.newContext({javaScriptEnabled:false,offline:true});const fallback=await noJs.newPage();await fallback.goto(pathToFileURL(path.join(root,'report.html')).href);
 assert.equal(await fallback.locator('figure[data-chart]:visible').count(),21+(fs.existsSync(path.join(results,'merge','metadata.json'))?6:0)+supplementalFigures);
 const result={groups,panels,presentationSelections:changes,linePaths,verified:['top-left reading guides and exported SVG labels','numeric line order on every axis scale and reordered inputs','every table in TABLES.md','all eligible scenario rows','visible grouping-power facets','presentation-only dropdowns','offline','tooltips','CSV raw/display units','SVG facets and legend','mobile width',String(21+(fs.existsSync(path.join(results,'merge','metadata.json'))?6:0)+supplementalFigures)+' no-JavaScript fallback figures'],errors,remoteRequests:requests};
 result.screenshots=shots;console.log(JSON.stringify(result));await browser.close();
})().catch(e=>{console.error(e);process.exit(1);});
