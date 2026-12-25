// 装置の指定期間に重なるロット実績を、1実績1行で表示する。
const equipmentGanttForm=document.querySelector('#equipment-gantt-form'),equipmentGanttMessage=document.querySelector('#equipment-gantt-message'),equipmentGanttCount=document.querySelector('#equipment-gantt-count'),equipmentGanttSummary=document.querySelector('#equipment-gantt-summary'),equipmentGanttChart=document.querySelector('#equipment-gantt-chart'),equipmentGanttDetails=document.querySelector('#equipment-gantt-details'),equipmentGanttZoom=document.querySelector('#equipment-gantt-zoom');
let equipmentGanttChoices=[],equipmentGanttRequest=0,equipmentGanttData=null;
function clearEquipmentGantt(){++equipmentGanttRequest;equipmentGanttData=null;equipmentGanttMessage.textContent='';equipmentGanttCount.textContent='';equipmentGanttSummary.textContent='';equipmentGanttChart.replaceChildren();equipmentGanttDetails.replaceChildren();}
function equipmentGanttOptions(level){const f=equipmentGanttForm.elements,items=equipmentGanttChoices.filter(c=>(level<1||c.line_id===f.line_id.value)&&(level<2||c.sb_id===f.sb_id.value));if(level===0)options(f.line_id,items.map(c=>c.line_id),'選択してください',lineNames);if(level===1)options(f.sb_id,items.map(c=>c.sb_id),'選択してください',processNames);if(level===2){const names=Object.fromEntries(items.map(c=>[c.wp_id,c.wp_name?.trim()||c.wp_id]));options(f.wp_id,items.map(c=>c.wp_id),'選択してください',names);}}
async function openEquipmentGantt(initial=null){
  clearEquipmentGantt();equipmentGanttForm.reset();equipmentGanttChoices=[];
  const f=equipmentGanttForm.elements;
  for(const k of ['line_id','sb_id','wp_id'])options(f[k],[],'選択してください');
  const end=new Date(),start=new Date(end);start.setDate(start.getDate()-6);
  const format=d=>[d.getFullYear(),String(d.getMonth()+1).padStart(2,'0'),String(d.getDate()).padStart(2,'0')].join('-');
  f.start_date.value=format(start);f.end_date.value=format(end);equipmentGanttZoom.value='1';
  const request=equipmentGanttRequest;
  try{
    const r=await fetch('/api/production-gantt/equipment-choices');if(!r.ok)throw new Error(await r.text());
    const rows=await r.json();if(request!==equipmentGanttRequest||document.querySelector('#equipment-gantt-view').hidden)return;
    equipmentGanttChoices=rows;equipmentGanttOptions(0);
    if(initial){
      if(!rows.some(c=>c.line_id===initial.line_id&&c.sb_id===initial.sb_id&&c.wp_id===initial.wp_id))throw new Error('指定された装置が見つかりません。検索条件を選び直してください。');
      f.line_id.value=initial.line_id;equipmentGanttOptions(1);
      f.sb_id.value=initial.sb_id;equipmentGanttOptions(2);
      f.wp_id.value=initial.wp_id;f.start_date.value=initial.start_date;f.end_date.value=initial.end_date;
      if(equipmentGanttForm.reportValidity())equipmentGanttForm.requestSubmit();
    }
  }catch(error){if(request===equipmentGanttRequest)equipmentGanttMessage.textContent=error.message||'検索条件を取得できませんでした。';}
}
for(const [key,level] of [['line_id',1],['sb_id',2]])equipmentGanttForm.elements[key].addEventListener('change',()=>{clearEquipmentGantt();if(level===1)options(equipmentGanttForm.elements.wp_id,[],'選択してください');equipmentGanttOptions(level);});
for(const key of ['wp_id','start_date','end_date'])equipmentGanttForm.elements[key].addEventListener('change',clearEquipmentGantt);
equipmentGanttZoom.addEventListener('change',()=>{if(equipmentGanttData)drawEquipmentGantt(equipmentGanttData);});
function equipmentGanttDetail(r){equipmentGanttDetails.replaceChildren();const h=document.createElement('strong');h.textContent=`ロット ${r.lot_id}　${r.op_id} / ${r.step_id}`;equipmentGanttDetails.append(h);for(const [label,value] of [['機種',r.pd_id],['装置',r.wp_name||r.wp_id],['装置ID',r.wp_id],['レシピ',r.recipe_id],['フロー区分',r.flow_class],['作業開始',r.work_start],['加工開始',r.proc_start],['加工終了',r.proc_end],['作業終了',r.work_end]]){const p=document.createElement('p');p.textContent=`${label}：${value??'記録なし'}`;equipmentGanttDetails.append(p);}}
function drawEquipmentGantt(data){
  equipmentGanttChart.replaceChildren();equipmentGanttDetails.replaceChildren();const day=86400000,from=Date.parse(data.filter.start_date+'T00:00:00Z'),to=Date.parse(data.filter.end_date+'T00:00:00Z')+day,days=(to-from)/day;
  const width=Math.min(4000000,Math.max(900,days*Math.max(75,100*Number(equipmentGanttZoom.value)))),grid=document.createElement('div');grid.className='gantt-grid';grid.style.setProperty('--timeline-width',`${width}px`);grid.style.setProperty('--day-width',`${width/days}px`);
  const head=document.createElement('div');head.className='gantt-row gantt-head';const title=document.createElement('div');title.className='gantt-label';title.textContent='ロット / 機種';const axis=document.createElement('div');axis.className='gantt-axis';const interval=Math.max(1,Math.ceil(75/(width/days)),Math.ceil(days/10000));for(let i=0;i<days;i+=interval){const tick=document.createElement('span');tick.style.left=`${i/days*100}%`;tick.textContent=ganttDay(from+i*day);axis.append(tick);}head.append(title,axis);grid.append(head);
  function bar(track,a,b,cls,label){if(a===null||b===null||b<=a||b<=from||a>=to)return;const left=(Math.max(a,from)-from)/(to-from)*100,right=(Math.min(b,to)-from)/(to-from)*100,el=document.createElement('div');el.className='gantt-bar '+cls;el.style.left=`${left}%`;el.style.width=`${right-left}%`;el.title=label;el.setAttribute('aria-label',label);track.append(el);}
  let incomplete=0;for(const r of data.rows){const row=document.createElement('div');row.className='gantt-row';const label=document.createElement('div');label.className='gantt-label';const button=document.createElement('button');button.type='button';button.className='gantt-detail-button';button.textContent=`${r.lot_id} / ${r.pd_id}`;button.addEventListener('click',()=>equipmentGanttDetail(r));label.append(button);const track=document.createElement('div');track.className='gantt-track';row.append(label,track);grid.append(row);
    const ws=ganttTime(r.work_start),ps=ganttTime(r.proc_start),pe=ganttTime(r.proc_end),we=ganttTime(r.work_end),workValid=ws!==null&&we!==null&&we>=ws,procValid=ps!==null&&pe!==null&&pe>=ps,consistent=workValid&&procValid&&ps>=ws&&pe<=we;
    if(consistent){bar(track,ws,ps,'gantt-work',`作業（加工前） ${ganttDate(ws)} ～ ${ganttDate(ps)}`);bar(track,ps,pe,'gantt-process',`加工 ${ganttDate(ps)} ～ ${ganttDate(pe)}`);bar(track,pe,we,'gantt-work',`作業（加工後） ${ganttDate(pe)} ～ ${ganttDate(we)}`);}else{if(workValid)bar(track,ws,we,'gantt-unknown',`作業（内訳不明） ${ganttDate(ws)} ～ ${ganttDate(we)}`);if(!workValid&&procValid)bar(track,ps,pe,'gantt-process',`加工 ${ganttDate(ps)} ～ ${ganttDate(pe)}`);incomplete++;}if(!track.children.length){const note=document.createElement('span');note.className='gantt-missing';note.textContent='表示できる時間幅なし';track.append(note);}}
  equipmentGanttChart.append(grid);equipmentGanttSummary.textContent=`時刻の欠損・前後関係の不一致：${incomplete} 件${interval>1?`　日付ラベル：${interval}日間隔`:''}`;equipmentGanttMessage.textContent='ロット名を選ぶと工程や記録された時刻を確認できます。';
}
equipmentGanttForm.addEventListener('submit',async event=>{event.preventDefault();clearEquipmentGantt();const request=equipmentGanttRequest,filter=Object.fromEntries(new FormData(equipmentGanttForm));if(filter.start_date>filter.end_date){equipmentGanttMessage.textContent='開始日は終了日以前を指定してください。';return;}equipmentGanttMessage.textContent='検索中…';try{const r=await fetch('/api/production-gantt/equipment?'+new URLSearchParams(filter));if(!r.ok)throw new Error(await r.text());const rows=await r.json();if(request!==equipmentGanttRequest)return;equipmentGanttCount.textContent=`${rows.length} 件`;if(!rows.length){equipmentGanttMessage.textContent='該当する実績はありません。';return;}equipmentGanttData={filter,rows};drawEquipmentGantt(equipmentGanttData);}catch(error){if(request===equipmentGanttRequest)equipmentGanttMessage.textContent=error.message||'検索できませんでした。';}});
