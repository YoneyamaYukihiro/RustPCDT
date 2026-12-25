// 材料と装置メンテナンスのコスト集計画面。
const costForm = document.querySelector('#cost-form'), costMessage = document.querySelector('#cost-message'), costRows = document.querySelector('#cost-rows'), costHeader = document.querySelector('#cost-header'), costCount = document.querySelector('#cost-count');
const costMonthSelect = document.querySelector('#cost-month-select'), costMonthValue = document.querySelector('#cost-month-value'), costMonthField = document.querySelector('#cost-month-field'), costMonthSelectLabel = document.querySelector('#cost-month-select-label'), costMonthTrigger = document.querySelector('#cost-month-trigger'), costMonthGrid = document.querySelector('#cost-month-grid');
const costYearMonth = document.querySelector('#cost-year-month'), costExcel = document.querySelector('#cost-excel');
const costPages = { materialcostbudget: ['MaterialCostBudget','材料コスト集計（予定）'], materialcostresult: ['MaterialCostResult','材料コスト集計（実績）'], wpmaintebudget: ['WpMainteBudget','装置メンテナンスコスト集計'] };
let costPage = null, costProducts = [], costRequest = 0, costMonthRequest = 0, costSnapshot = null;
function clearCostResult(){++costRequest;costRows.replaceChildren();costHeader.replaceChildren();costCount.textContent='';costMessage.textContent='';costExcel.disabled=true;costSnapshot=null;}
function closeCostMonthPicker() { costMonthGrid.hidden = true; costMonthTrigger.setAttribute('aria-expanded','false'); }
function resetCostMonths() {
  costMonthValue.value = ''; costMonthTrigger.disabled = true; costMonthTrigger.firstChild.textContent = '選択してください ';
  costMonthTrigger.setAttribute('aria-label','月を選択してください'); closeCostMonthPicker();
  options(costMonthSelect, [], '選択してください'); costMonthGrid.replaceChildren();
}
function setCostBudgetMonths(months) {
  const available = new Set(months.map(Number).filter(n => Number.isInteger(n) && n >= 1 && n <= 12));
  costMonthGrid.replaceChildren();
  for (let month=1; month<=12; month++) {
    const button=document.createElement('button'); button.type='button'; button.textContent=month+'月';
    button.disabled=!available.has(month); button.setAttribute('aria-pressed','false');
    button.addEventListener('click',()=>{
      costMonthValue.value=String(month); costMonthTrigger.firstChild.textContent=month+'月 ';
      costMonthTrigger.setAttribute('aria-label',month+'月を選択中。月を変更');
      for(const item of costMonthGrid.querySelectorAll('button'))item.setAttribute('aria-pressed',String(item===button));
      clearCostResult();
      closeCostMonthPicker();costMonthTrigger.focus();
    });
    costMonthGrid.append(button);
  }
  costMonthTrigger.disabled=available.size===0;
  if(!available.size)costMessage.textContent='選択できる投入予定の月がありません。';
}
costMonthTrigger.addEventListener('click',()=>{const opening=costMonthGrid.hidden;costMonthGrid.hidden=!opening;costMonthTrigger.setAttribute('aria-expanded',String(opening));if(opening)costMonthGrid.querySelector('button:not(:disabled)')?.focus();});
costMonthField.addEventListener('keydown',event=>{if(event.key==='Escape'&&!costMonthGrid.hidden){event.preventDefault();closeCostMonthPicker();costMonthTrigger.focus();}});
document.addEventListener('click',event=>{if(!costMonthField.contains(event.target))closeCostMonthPicker();});
async function openCost(path) {
  costPage = costPages[path]; clearCostResult(); const request = costRequest; ++costMonthRequest; costForm.reset();
  document.querySelector('#cost-title').textContent = costPage[1];
  const maintenance = path === 'wpmaintebudget', actual = path === 'materialcostresult', budget = path === 'materialcostbudget';
  costMonthField.hidden=!budget;costMonthSelectLabel.hidden=budget||actual;costMonthSelect.disabled=budget||actual;costMonthSelect.required=maintenance;costMonthValue.disabled=!budget;
  document.querySelector('#cost-year-month-label').hidden=!actual;costYearMonth.disabled=!actual;costYearMonth.required=actual;
  const now=new Date();costYearMonth.value=now.getFullYear()+'-'+String(now.getMonth()+1).padStart(2,'0');
  costExcel.hidden=!actual;
  resetCostMonths();
  document.querySelector('#cost-design-label').hidden = maintenance; costForm.elements.design_rule_id.required = false;
  document.querySelector('#cost-category-label').hidden = !maintenance; costForm.elements.category.required = maintenance;
  for (const key of ['line_id','sb_id']) options(costForm.elements[key], [], '選択してください');
  options(costForm.elements.design_rule_id, [], 'すべて');
  try { const response = await fetch('/api/cost/choices?' + new URLSearchParams({page:costPage[0]})); if (!response.ok) throw new Error(await response.text()); const data = await response.json(); if (request !== costRequest) return; costProducts = data.products; options(costForm.elements.line_id, costProducts.map(p => p.line_id), '選択してください', lineNames); }
  catch (error) { if (request === costRequest) costMessage.textContent = error.message || '検索条件を取得できませんでした。'; }
}
costForm.elements.line_id.addEventListener('change', () => {
  clearCostResult(); ++costMonthRequest; const line = costForm.elements.line_id.value;
  options(costForm.elements.sb_id, costProducts.filter(p => p.line_id === line).map(p => p.sb_id), '選択してください', processNames);
  options(costForm.elements.design_rule_id, [], 'すべて'); resetCostMonths();
});
costForm.elements.sb_id.addEventListener('change', async () => {
  clearCostResult(); const request = ++costMonthRequest, line = costForm.elements.line_id.value, sb = costForm.elements.sb_id.value;
  options(costForm.elements.design_rule_id, costProducts.filter(p => p.line_id === line && p.sb_id === sb && p.design_rule_id).map(p => p.design_rule_id), 'すべて');
  resetCostMonths(); if (!sb) return;
  if (costPage[0] === 'MaterialCostResult') return;
  try { const response = await fetch('/api/cost/choices?' + new URLSearchParams({page:costPage[0],line_id:line,sb_id:sb})); if (!response.ok) throw new Error(await response.text()); const data = await response.json(); if (request === costMonthRequest) { if (costPage[0] === 'MaterialCostBudget') setCostBudgetMonths(data.months); else options(costMonthSelect, data.months.map(String), '選択してください'); } }
  catch (error) { if (request === costMonthRequest) costMessage.textContent = error.message || '月を取得できませんでした。'; }
});
costForm.elements.design_rule_id.addEventListener('change',clearCostResult);
costForm.elements.category.addEventListener('change',clearCostResult);
costMonthSelect.addEventListener('change',clearCostResult);
costYearMonth.addEventListener('change',clearCostResult);
costForm.addEventListener('submit', async event => {
  event.preventDefault(); clearCostResult(); const request = costRequest, page = costPage[0];
  if (page === 'MaterialCostBudget' && !costMonthValue.value) { costMessage.textContent = costMonthTrigger.disabled ? 'ライン・工程を選び、投入予定の月を確認してください。' : '月を選択してください。'; if(!costMonthTrigger.disabled)costMonthTrigger.focus(); return; }
  closeCostMonthPicker();costMessage.textContent = '集計中…';
  const params = new URLSearchParams(new FormData(costForm)); params.set('page',page);
  if(page==='MaterialCostResult'){const [year,month]=costYearMonth.value.split('-').map(Number);params.set('year',String(year));params.set('month',String(month));}
  try {
    const response = await fetch('/api/cost/' + (page === 'WpMainteBudget' ? 'maintenance' : 'material') + '?' + params); if (!response.ok) throw new Error(await response.text()); const data = await response.json(); if (request !== costRequest) return;
    const columns = page === 'WpMainteBudget' ? [['装置ID','wp_id'],['装置名','wp_name'],['エリア','op_area'],['周期コスト（円/月）','work_cycle_cost'],['集積コスト（円/月）','recipe_accumulate_cost'],['保守合計（円/月）','total_cost']] : [['材料カテゴリ','material_category'],['部品コード','prts_cd'],['材料名','material_name'],['単価','material_uc'],['単位','unit'],['使用量','use_value'],['WF数','wf_input'],['材料コスト','material_cost'],['注意','warning']];
    const numericColumns = new Set(['material_uc','use_value','wf_input','material_cost','work_cycle_cost','recipe_accumulate_cost','total_cost']);
    for (const [label] of columns) { const th = document.createElement('th'); th.textContent = label; costHeader.append(th); }
    for (const row of data) { const tr = document.createElement('tr'); for (const [,key] of columns) { const td = cell(tr,row[key]); if (numericColumns.has(key)) td.classList.add('numeric'); } costRows.append(tr); }
    if(page==='MaterialCostResult' && data.length){
      costSnapshot={filter:{page,line_id:params.get('line_id'),sb_id:params.get('sb_id'),design_rule_id:params.get('design_rule_id'),year:Number(params.get('year')),month:Number(params.get('month'))},rows:data,line_name:costForm.elements.line_id.selectedOptions[0].textContent,sb_name:costForm.elements.sb_id.selectedOptions[0].textContent};
      costExcel.disabled=false;
    }
    costCount.textContent = `${data.length} 件`; costMessage.textContent = data.length ? '' : '該当するデータはありません。';
  } catch (error) { if (request === costRequest) costMessage.textContent = error.message || '集計できませんでした。'; }
});
costExcel.addEventListener('click',async()=>{
  if(!costSnapshot)return;const snapshot=costSnapshot;costExcel.disabled=true;
  try{
    const response=await fetch('/api/cost/material-result/excel',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(snapshot)});
    if(!response.ok)throw new Error(await response.text());
    const url=URL.createObjectURL(await response.blob()),link=document.createElement('a');link.href=url;link.download='cost_material_result.xlsx';link.click();setTimeout(()=>URL.revokeObjectURL(url),1000);
  }catch(error){if(costSnapshot===snapshot)costMessage.textContent=error.message||'Excel を出力できませんでした。';}
  finally{if(costSnapshot===snapshot)costExcel.disabled=false;}
});
