// 月別の装置加工実績を重複なく集計する。
const utilizationForm=document.querySelector('#equipment-utilization-form');
const utilizationRows=document.querySelector('#equipment-utilization-rows');
const utilizationMessage=document.querySelector('#equipment-utilization-message');
const utilizationCount=document.querySelector('#equipment-utilization-count');
const utilizationPeriod=document.querySelector('#equipment-utilization-period');
const utilizationSortButtons=[...document.querySelectorAll('.utilization-sort')];
let utilizationChoices=[],utilizationRequest=0,utilizationData=[],utilizationFilter=null,utilizationSortKey=null,utilizationSortDirection=1;
function clearUtilization(){++utilizationRequest;utilizationData=[];utilizationFilter=null;utilizationRows.replaceChildren();utilizationMessage.textContent='';utilizationCount.textContent='';utilizationPeriod.textContent='';}
async function openEquipmentUtilization(){
  clearUtilization(); utilizationForm.reset(); utilizationChoices=[];
  const f=utilizationForm.elements;
  options(f.line_id,[],'選択してください');options(f.sb_id,[],'選択してください');
  const now=new Date();f.month.value=now.getFullYear()+'-'+String(now.getMonth()+1).padStart(2,'0');
  const request=utilizationRequest;
  try {
    const response=await fetch('/api/equipment-utilization/choices'); if(!response.ok) throw new Error(await response.text());
    const choices=await response.json(); if(request!==utilizationRequest)return;
    utilizationChoices=choices;options(f.line_id,choices.map(c=>c.line_id),'選択してください',lineNames);
  } catch(error){if(request===utilizationRequest)utilizationMessage.textContent=error.message||'検索条件を取得できませんでした。';}
}
utilizationForm.elements.line_id.addEventListener('change',()=>{
  clearUtilization();
  options(utilizationForm.elements.sb_id,utilizationChoices.filter(c=>c.line_id===utilizationForm.elements.line_id.value).map(c=>c.sb_id),'選択してください',processNames);
});
for(const key of ['sb_id','month'])utilizationForm.elements[key].addEventListener('change',clearUtilization);
function utilizationHours(us){return (us/3600000000).toLocaleString('ja-JP',{minimumFractionDigits:2,maximumFractionDigits:2});}
function utilizationStatus(r){return r.incomplete_count?'時刻不完全':r.interval_count?'処理実績あり':'実績なし';}
function utilizationValue(r,key){
  if(key==='status')return utilizationStatus(r);
  if(key==='use_flag')return r.use_flag===1?'使用':r.use_flag===0?'未使用':'不明';
  if(key==='rate')return r.total_us ? r.process_us/r.total_us : null;
  if(['process_us','idle_us','total_us'].includes(key) && !r.total_us)return null;
  return r[key] ?? null;
}
function updateUtilizationSortHeaders(){
  for(const button of utilizationSortButtons){
    const active=button.dataset.sort===utilizationSortKey;
    if(active)button.parentElement.setAttribute('aria-sort',utilizationSortDirection===1?'ascending':'descending');
    else button.parentElement.removeAttribute('aria-sort');
    button.querySelector('span').textContent=active?(utilizationSortDirection===1?' ▲':' ▼'):' ⇅';
  }
}
function renderUtilization(){
  utilizationRows.replaceChildren();
  const rows=utilizationData.map((row,index)=>({row,index}));
  if(utilizationSortKey)rows.sort((a,b)=>{
    const x=utilizationValue(a.row,utilizationSortKey),y=utilizationValue(b.row,utilizationSortKey);
    if(x===null || y===null)return x===y?a.index-b.index:x===null?1:-1;
    const comparison=typeof x==='number' && typeof y==='number' ? x-y : String(x).localeCompare(String(y),'ja',{numeric:true});
    return comparison ? Math.sign(comparison)*utilizationSortDirection : a.index-b.index;
  });
  for(const {row:r} of rows){
    const tr=document.createElement('tr');
    const idCell=cell(tr,'');const link=document.createElement('button');
    link.type='button';link.className='gantt-detail-button';link.textContent=r.wp_id;
    link.setAttribute('aria-label',`${r.wp_name}（${r.wp_id}）の装置ガントチャートを表示`);
    link.addEventListener('click',()=>{if(utilizationFilter)openPage('equipment-gantt',{...utilizationFilter,wp_id:r.wp_id});});
    idCell.append(link);
    for(const value of [r.wp_name,utilizationValue(r,'use_flag'),utilizationStatus(r)])cell(tr,value);
    const rate=r.total_us ? 100*r.process_us/r.total_us : null;
    cell(tr,rate===null?'—':rate.toFixed(1)+'%');
    const graph=cell(tr,'');
    if(rate!==null){const bar=document.createElement('span');bar.className='utilization-bar';bar.setAttribute('aria-hidden','true');
      const fill=document.createElement('span');fill.style.width=rate+'%';bar.append(fill);graph.append(bar);}
    else graph.textContent='—';
    for(const value of [r.total_us?utilizationHours(r.process_us):'—',r.total_us?utilizationHours(r.idle_us):'—',r.total_us?utilizationHours(r.total_us):'—',r.incomplete_count])cell(tr,value);
    utilizationRows.append(tr);
  }
}
for(const button of utilizationSortButtons)button.addEventListener('click',()=>{
  const key=button.dataset.sort;
  if(utilizationSortKey===key)utilizationSortDirection*=-1;
  else {utilizationSortKey=key;utilizationSortDirection=1;}
  updateUtilizationSortHeaders();renderUtilization();
});
utilizationForm.addEventListener('submit',async event=>{
  event.preventDefault();clearUtilization();const request=utilizationRequest;
  utilizationMessage.textContent='検索中…';
  try {
    const response=await fetch('/api/equipment-utilization?'+new URLSearchParams(new FormData(utilizationForm)));
    if(!response.ok)throw new Error(await response.text());
    const data=await response.json();if(request!==utilizationRequest)return;
    utilizationPeriod.textContent=data.through_date ? `集計期間：${utilizationForm.elements.month.value}-01 ～ ${data.through_date}（日本時間）` : '当月の実績がないため、集計期間を確定できません。';
    const month=utilizationForm.elements.month.value,[year,monthNumber]=month.split('-').map(Number);
    const endDate=data.through_date || new Date(Date.UTC(year,monthNumber,0)).toISOString().slice(0,10);
    utilizationFilter={line_id:utilizationForm.elements.line_id.value,sb_id:utilizationForm.elements.sb_id.value,start_date:month+'-01',end_date:endDate};
    utilizationData=data.rows;renderUtilization();
    utilizationCount.textContent=data.rows.length+' 件';
    utilizationMessage.textContent=data.rows.length?'':'該当する装置がありません。';
  } catch(error){if(request===utilizationRequest)utilizationMessage.textContent=error.message||'検索できませんでした。';}
});
