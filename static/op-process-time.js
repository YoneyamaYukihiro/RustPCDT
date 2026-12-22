// 大工程の実績検索と、表示中の結果の Excel 出力。
const opForm = document.querySelector('#op-process-form'), opRows = document.querySelector('#op-process-rows'), opMessage = document.querySelector('#op-process-message'), opCount = document.querySelector('#op-process-count'), opLead = document.querySelector('#op-process-lead'), opExcel = document.querySelector('#op-process-excel');
let opChoices = [], opRequest = 0, opSnapshot = null;
function clearOpResult() { ++opRequest; opRows.replaceChildren(); opCount.textContent = ''; opLead.textContent = ''; opMessage.textContent = ''; opExcel.disabled = true; opSnapshot = null; }
function opOptions(index) { const keys = ['line_id','sb_id','pd_id'], key = keys[index]; const selected = opChoices.filter(c => keys.slice(0,index).every(k => c[k] === opForm.elements[k].value)); options(opForm.elements[key], selected.map(c => c[key]), '選択してください', key === 'line_id' ? lineNames : key === 'sb_id' ? processNames : null); }
async function openOpProcess() {
  clearOpResult(); opForm.reset(); opChoices = [];
  for (const key of ['line_id','sb_id','pd_id']) options(opForm.elements[key], [], '選択してください');
  const end = new Date(); end.setDate(end.getDate()-1); const start = new Date(end); start.setMonth(start.getMonth()-1);
  const localDate = d => [d.getFullYear(), String(d.getMonth()+1).padStart(2,'0'), String(d.getDate()).padStart(2,'0')].join('-');
  opForm.elements.start_date.value = localDate(start); opForm.elements.end_date.value = localDate(end);
  const request = opRequest;
  try { const response = await fetch('/api/production/choices?page=OpProcessTime'); if (!response.ok) throw new Error(await response.text()); const choices = await response.json(); if (request !== opRequest) return; opChoices = choices; opOptions(0); } catch (error) { if (request === opRequest) opMessage.textContent = error.message || '検索条件を取得できませんでした。'; }
}
['line_id','sb_id','pd_id'].forEach((key,index) => opForm.elements[key].addEventListener('change', () => { clearOpResult(); for (const k of ['line_id','sb_id','pd_id'].slice(index+1)) options(opForm.elements[k], [], '選択してください'); if (index < 2 && opForm.elements[key].value) opOptions(index+1); }));
for (const key of ['start_date','end_date']) opForm.elements[key].addEventListener('change', clearOpResult);
function opNumber(value) { const n = Number(value); return Number.isFinite(n) ? n.toLocaleString('ja-JP',{minimumFractionDigits:3,maximumFractionDigits:3}) : '—'; }
opForm.addEventListener('submit', async event => {
  event.preventDefault(); clearOpResult(); const request = opRequest, filter = Object.fromEntries(new FormData(opForm));
  if (filter.start_date > filter.end_date) { opMessage.textContent = '開始日は終了日以前を指定してください。'; return; }
  opMessage.textContent = '検索中…';
  try { const response = await fetch('/api/op-process-time?' + new URLSearchParams(filter)); if (!response.ok) throw new Error(await response.text()); const data = await response.json(); if (request !== opRequest) return;
    for (const row of data.rows) { const tr = document.createElement('tr'); for (const key of ['step_num','op_id','work_avg','work_min','work_max','wait_avg','wait_min','wait_max','process_count']) cell(tr, ['work_avg','work_min','work_max','wait_avg','wait_min','wait_max'].includes(key) ? opNumber(row[key]) : row[key]); opRows.append(tr); }
    opCount.textContent = `${data.rows.length} 件`; opLead.textContent = data.rows.length ? `リードタイム：${opNumber(data.lead_days)} 日` : ''; opMessage.textContent = data.rows.length ? '' : '該当する工程データはありません。';
    opSnapshot = {filter, data, line_name: opForm.elements.line_id.selectedOptions[0].textContent, sb_name: opForm.elements.sb_id.selectedOptions[0].textContent}; opExcel.disabled = !data.rows.length;
  } catch (error) { if (request === opRequest) opMessage.textContent = error.message || '検索できませんでした。'; }
});
opExcel.addEventListener('click', async () => { if (!opSnapshot) return; const snapshot = opSnapshot; opExcel.disabled = true; try { const response = await fetch('/api/op-process-time/excel',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(snapshot)}); if (!response.ok) throw new Error(await response.text()); const url = URL.createObjectURL(await response.blob()); const link = document.createElement('a'); link.href = url; link.download = 'OpProcessTime.xlsx'; link.click(); setTimeout(() => URL.revokeObjectURL(url),1000); } catch (error) { opMessage.textContent = error.message || 'Excel を出力できませんでした。'; } finally { if (opSnapshot === snapshot) opExcel.disabled = false; } });
