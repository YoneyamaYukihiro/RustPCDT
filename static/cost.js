// 材料と装置メンテナンスのコスト集計画面。
const costForm = document.querySelector('#cost-form'), costMessage = document.querySelector('#cost-message'), costRows = document.querySelector('#cost-rows'), costHeader = document.querySelector('#cost-header');
const costPages = { materialcostbudget: ['MaterialCostBudget','材料コスト集計（予定）'], materialcostresult: ['MaterialCostResult','材料コスト集計（実績）'], wpmaintebudget: ['WpMainteBudget','装置メンテナンスコスト集計'] };
let costPage = null, costProducts = [], costRequest = 0;
async function openCost(path) {
  costPage = costPages[path]; const request = ++costRequest; costForm.reset(); costRows.replaceChildren(); costHeader.replaceChildren(); costMessage.textContent = '';
  document.querySelector('#cost-title').textContent = costPage[1];
  const maintenance = path === 'wpmaintebudget', actual = path === 'materialcostresult';
  document.querySelector('#cost-design-label').hidden = maintenance; costForm.elements.design_rule_id.required = !maintenance;
  document.querySelector('#cost-category-label').hidden = !maintenance; costForm.elements.category.required = maintenance;
  document.querySelector('#cost-year-label').hidden = !actual; costForm.elements.year.required = actual; costForm.elements.year.value = new Date().getFullYear();
  for (const key of ['line_id','sb_id','design_rule_id','month']) options(costForm.elements[key], [], '選択してください');
  try { const response = await fetch('/api/cost/choices?' + new URLSearchParams({page:costPage[0]})); if (!response.ok) throw new Error(await response.text()); const data = await response.json(); if (request !== costRequest) return; costProducts = data.products; options(costForm.elements.line_id, costProducts.map(p => p.line_id), '選択してください', lineNames); }
  catch (error) { if (request === costRequest) costMessage.textContent = error.message || '検索条件を取得できませんでした。'; }
}
costForm.elements.line_id.addEventListener('change', () => {
  ++costRequest; costRows.replaceChildren(); costMessage.textContent = ''; const line = costForm.elements.line_id.value;
  options(costForm.elements.sb_id, costProducts.filter(p => p.line_id === line).map(p => p.sb_id), '選択してください', processNames);
  options(costForm.elements.design_rule_id, [], '選択してください'); options(costForm.elements.month, [], '選択してください');
});
costForm.elements.sb_id.addEventListener('change', async () => {
  const request = ++costRequest, line = costForm.elements.line_id.value, sb = costForm.elements.sb_id.value; costRows.replaceChildren(); costMessage.textContent = '';
  options(costForm.elements.design_rule_id, costProducts.filter(p => p.line_id === line && p.sb_id === sb && p.design_rule_id).map(p => p.design_rule_id), '選択してください');
  options(costForm.elements.month, [], '選択してください'); if (!sb) return;
  if (costPage[0] === 'MaterialCostResult') { options(costForm.elements.month, Array.from({length:12}, (_,i) => String(i+1)), '選択してください'); return; }
  try { const response = await fetch('/api/cost/choices?' + new URLSearchParams({page:costPage[0],line_id:line,sb_id:sb})); if (!response.ok) throw new Error(await response.text()); const data = await response.json(); if (request === costRequest) options(costForm.elements.month, data.months.map(String), '選択してください'); }
  catch (error) { if (request === costRequest) costMessage.textContent = error.message || '月を取得できませんでした。'; }
});
costForm.addEventListener('submit', async event => {
  event.preventDefault(); const request = ++costRequest, page = costPage[0]; costRows.replaceChildren(); costHeader.replaceChildren(); costMessage.textContent = '集計中…';
  const params = new URLSearchParams(new FormData(costForm)); params.set('page',page);
  try {
    const response = await fetch('/api/cost/' + (page === 'WpMainteBudget' ? 'maintenance' : 'material') + '?' + params); if (!response.ok) throw new Error(await response.text()); const data = await response.json(); if (request !== costRequest) return;
    const columns = page === 'WpMainteBudget' ? [['装置ID','wp_id'],['装置名','wp_name'],['エリア','op_area'],['周期コスト（円/月）','work_cycle_cost'],['集積コスト（円/月）','recipe_accumulate_cost'],['保守合計（円/月）','total_cost']] : [['材料カテゴリ','material_category'],['部品コード','prts_cd'],['材料名','material_name'],['単価','material_uc'],['単位','unit'],['使用量','use_value'],['WF数','wf_input'],['材料コスト','material_cost'],['注意','warning']];
    const numericColumns = new Set(['material_uc','use_value','wf_input','material_cost','work_cycle_cost','recipe_accumulate_cost','total_cost']);
    for (const [label] of columns) { const th = document.createElement('th'); th.textContent = label; costHeader.append(th); }
    for (const row of data) { const tr = document.createElement('tr'); for (const [,key] of columns) { const td = cell(tr,row[key]); if (numericColumns.has(key)) td.classList.add('numeric'); } costRows.append(tr); }
    costMessage.textContent = data.length ? `${data.length} 件` : '該当するデータはありません。';
  } catch (error) { if (request === costRequest) costMessage.textContent = error.message || '集計できませんでした。'; }
});
