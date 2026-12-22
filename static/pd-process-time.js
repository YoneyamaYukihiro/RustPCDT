// 機種の小工程の実績検索と、表示中の結果の Excel 出力。
const pdForm = document.querySelector('#pd-process-form'), pdRows = document.querySelector('#pd-process-rows'), pdMessage = document.querySelector('#pd-process-message'), pdCount = document.querySelector('#pd-process-count'), pdLead = document.querySelector('#pd-process-lead'), pdExcel = document.querySelector('#pd-process-excel');
let pdChoices = [], pdRequest = 0, pdSnapshot = null;
function clearPdResult() { ++pdRequest; pdRows.replaceChildren(); pdCount.textContent = ''; pdLead.textContent = ''; pdMessage.textContent = ''; pdExcel.disabled = true; pdSnapshot = null; }
function pdOptions(index) { const keys = ['line_id','sb_id','pd_id'], key = keys[index]; const selected = pdChoices.filter(c => keys.slice(0,index).every(k => c[k] === pdForm.elements[k].value)); options(pdForm.elements[key], selected.map(c => c[key]), '選択してください', key === 'line_id' ? lineNames : key === 'sb_id' ? processNames : null); }
async function openPdProcess() {
  clearPdResult(); pdForm.reset(); pdChoices = [];
  for (const key of ['line_id','sb_id','pd_id']) options(pdForm.elements[key], [], '選択してください');
  const end = new Date(); end.setDate(end.getDate()-1); const start = new Date(end); start.setMonth(start.getMonth()-1);
  const localDate = d => [d.getFullYear(), String(d.getMonth()+1).padStart(2,'0'), String(d.getDate()).padStart(2,'0')].join('-');
  pdForm.elements.start_date.value = localDate(start); pdForm.elements.end_date.value = localDate(end);
  const request = pdRequest;
  try { const response = await fetch('/api/production/choices?page=PdRawProcessTime'); if (!response.ok) throw new Error(await response.text()); const choices = await response.json(); if (request !== pdRequest) return; pdChoices = choices; pdOptions(0); } catch (error) { if (request === pdRequest) pdMessage.textContent = error.message || '検索条件を取得できませんでした。'; }
}
['line_id','sb_id','pd_id'].forEach((key,index) => pdForm.elements[key].addEventListener('change', () => { clearPdResult(); for (const k of ['line_id','sb_id','pd_id'].slice(index+1)) options(pdForm.elements[k], [], '選択してください'); if (index < 2 && pdForm.elements[key].value) pdOptions(index+1); }));
for (const key of ['start_date','end_date']) pdForm.elements[key].addEventListener('change', clearPdResult);
function pdNumber(value) { const n = Number(value); return Number.isFinite(n) ? n.toLocaleString('ja-JP',{minimumFractionDigits:3,maximumFractionDigits:3}) : '—'; }
pdForm.addEventListener('submit', async event => {
  event.preventDefault(); clearPdResult(); const request = pdRequest, filter = Object.fromEntries(new FormData(pdForm));
  if (filter.start_date > filter.end_date) { pdMessage.textContent = '開始日は終了日以前を指定してください。'; return; }
  pdMessage.textContent = '検索中…';
  try { const response = await fetch('/api/pd-process-time?' + new URLSearchParams(filter)); if (!response.ok) throw new Error(await response.text()); const data = await response.json(); if (request !== pdRequest) return;
    for (const row of data.rows) { const tr = document.createElement('tr'); for (const key of ['step_num','op_id','step_id','work_avg','work_min','work_max','wait_avg','wait_min','wait_max','process_count']) cell(tr, ['work_avg','work_min','work_max','wait_avg','wait_min','wait_max'].includes(key) ? pdNumber(row[key]) : row[key]); pdRows.append(tr); }
    pdCount.textContent = `${data.rows.length} 件`; pdLead.textContent = data.rows.length ? `リードタイム：${pdNumber(data.lead_days)} 日` : ''; pdMessage.textContent = data.rows.length ? '' : '該当する工程データはありません。';
    pdSnapshot = {filter, data, line_name: pdForm.elements.line_id.selectedOptions[0].textContent, sb_name: pdForm.elements.sb_id.selectedOptions[0].textContent}; pdExcel.disabled = !data.rows.length;
  } catch (error) { if (request === pdRequest) pdMessage.textContent = error.message || '検索できませんでした。'; }
});
pdExcel.addEventListener('click', async () => { if (!pdSnapshot) return; const snapshot = pdSnapshot; pdExcel.disabled = true; try { const response = await fetch('/api/pd-process-time/excel',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(snapshot)}); if (!response.ok) throw new Error(await response.text()); const url = URL.createObjectURL(await response.blob()); const link = document.createElement('a'); link.href = url; link.download = 'PdRawProcessTime.xlsx'; link.click(); setTimeout(() => URL.revokeObjectURL(url),1000); } catch (error) { pdMessage.textContent = error.message || 'Excel を出力できませんでした。'; } finally { if (pdSnapshot === snapshot) pdExcel.disabled = false; } });
