// 製造設定画面の検索条件、一覧、保存操作を管理する。
const productionPages = {
  leadtimelist: { name: 'LeadTimeList', form: document.querySelector('#lead-list-form'), rows: document.querySelector('#lead-list-rows'), message: document.querySelector('#lead-list-message'), count: document.querySelector('#lead-list-count') },
  leadtimesetting: { name: 'LeadTimeSetting', form: document.querySelector('#lead-setting-form'), rows: document.querySelector('#lead-setting-rows'), message: document.querySelector('#lead-setting-message'), count: document.querySelector('#lead-setting-count'), save: document.querySelector('#lead-save'), excelExport: document.querySelector('#lead-excel-export'), excelFile: document.querySelector('#lead-excel-file') },
  wfforecastmaster: { name: 'WfForecastMaster', form: document.querySelector('#forecast-form'), rows: document.querySelector('#forecast-rows'), message: document.querySelector('#forecast-message'), count: document.querySelector('#forecast-count'), save: document.querySelector('#forecast-save'), excelExport: document.querySelector('#forecast-excel-export'), excelFile: document.querySelector('#forecast-excel-file') }
};
// 選択肢の表示名だけを変換し、送信値には既存 DB の ID を使う。
const processNames = { '0A0': '共通', '0B0': 'Facility', '1A0': '基板', '2A0': '組立', '3A0': '防湿ALD', 'B120': '基板', 'B220': '組立' };
const lineNames = { 'H1': '千歳H1', 'E2': '諏訪南E2' };
function options(select, values, placeholder, names = null) {
  select.replaceChildren(new Option(placeholder, ''));
  const unique = [...new Set(values)].sort();
  const labels = unique.map(value => names?.[value] || value);
  for (let i = 0; i < unique.length; i++) {
    const label = labels.indexOf(labels[i]) === labels.lastIndexOf(labels[i]) ? labels[i] : `${labels[i]} (${unique[i]})`;
    select.add(new Option(label, unique[i]));
  }
}
// 条件変更時に既存結果を破棄し、処理中の古い応答を無効にする。
function clearProduction(p) { p.sequence = (p.sequence || 0) + 1; p.rows.replaceChildren(); p.loaded = null; p.message.textContent = ''; p.count.textContent = ''; if(p.name==='LeadTimeSetting')document.querySelector('#lead-total').textContent=''; if (p.save) p.save.disabled = true; if (p.excelExport) { p.excelExport.disabled = true; p.excelFile.disabled = true; p.excelFile.value = ''; } }
function setProductionBusy(p, busy) {
  for (const element of p.form.querySelectorAll('input, select, button')) element.disabled = busy;
  for (const element of p.rows.querySelectorAll('input')) element.disabled = busy || currentIdentity.user.save_authority_flag !== 1;
  if (!busy && p.save) p.save.disabled = !p.loaded || currentIdentity.user.save_authority_flag !== 1;
  if (p.excelExport) { p.excelExport.disabled = busy || !p.loaded?.data.length; p.excelFile.disabled = busy || !p.loaded?.data.length || currentIdentity.user.save_authority_flag !== 1; }
}
async function openProduction(path) {
  const p = productionPages[path]; clearProduction(p); p.form.reset();
  const sequence = p.sequence;
  try {
    const response = await fetch('/api/production/choices?' + new URLSearchParams({page:p.name}));
    if (!response.ok) throw new Error('検索条件を取得できませんでした。');
    const choices = await response.json(); if (sequence !== p.sequence) return; p.choices = choices;
    options(p.form.elements.line_id, choices.map(c => c.line_id), path === 'leadtimelist' ? 'すべて' : '選択してください', lineNames);
    options(p.form.elements.sb_id, [], path === 'leadtimelist' ? 'すべて' : '選択してください');
    if (p.form.elements.pd_id) options(p.form.elements.pd_id, [], '選択してください');
  } catch (error) { if (sequence === p.sequence) p.message.textContent = error.message; }
}
for (const [path, p] of Object.entries(productionPages)) {
  p.form.elements.line_id.addEventListener('change', () => {
    clearProduction(p); const line = p.form.elements.line_id.value;
    options(p.form.elements.sb_id, (p.choices || []).filter(c => !line || c.line_id === line).map(c => c.sb_id), path === 'leadtimelist' ? 'すべて' : '選択してください', processNames);
    if (p.form.elements.pd_id) options(p.form.elements.pd_id, [], '選択してください');
  });
  p.form.elements.sb_id.addEventListener('change', () => {
    clearProduction(p); if (p.form.elements.pd_id) options(p.form.elements.pd_id, (p.choices || []).filter(c => c.line_id === p.form.elements.line_id.value && c.sb_id === p.form.elements.sb_id.value).map(c => c.pd_id), '選択してください');
  });
  if (p.form.elements.pd_id) p.form.elements.pd_id.addEventListener('change', () => clearProduction(p));
  p.form.addEventListener('submit', async event => {
    event.preventDefault(); clearProduction(p); const sequence = p.sequence;
    const filter = Object.fromEntries(new FormData(p.form));
    const endpoint = path === 'leadtimelist' ? 'lead-list' : path === 'leadtimesetting' ? 'lead-setting' : 'forecast';
    p.message.textContent = '読み込み中…';
    try {
      const response = await fetch('/api/production/' + endpoint + '?' + new URLSearchParams(filter));
      if (!response.ok) throw new Error(await response.text() || '検索できませんでした。');
      const data = await response.json(); if (sequence !== p.sequence) return;
      p.loaded = {filter, data}; p.count.textContent = `${data.length} 件`; p.message.textContent = data.length ? '' : '該当するデータはありません。';
      if (path === 'leadtimelist') renderLeadList(p, data); else if (path === 'leadtimesetting') renderLeadSetting(p, data); else renderForecast(p, data);
      if (p.save) p.save.disabled = !data.length || currentIdentity.user.save_authority_flag !== 1;
      if (p.excelExport) { p.excelExport.disabled = !data.length; p.excelFile.disabled = !data.length || currentIdentity.user.save_authority_flag !== 1; }
    } catch (error) { if (sequence === p.sequence) p.message.textContent = error.message || '検索できませんでした。'; }
  });
}
function cell(tr, value) { const td = document.createElement('td'); td.textContent = value ?? '—'; tr.append(td); return td; }
function renderLeadList(p, data) {
  for (const r of data) { const tr = document.createElement('tr'); for (const key of ['line_id','sb_id','pd_id','design_rule_id','pd_category','lead_time_days','update_user_name','update_time']) cell(tr, key === 'line_id' ? (lineNames[r[key]] || r[key]) : key === 'sb_id' ? (processNames[r[key]] || r[key]) : r[key]); p.rows.append(tr); }
}
// 処理時間とリードタイムの画面上の概算を入力に合わせて更新する。
function renderLeadSetting(p, data) {
  const total = document.querySelector('#lead-total');
  function recalc() { let hours = 0; for (const tr of p.rows.children) { const inputs = tr.querySelectorAll('input'); const product = Number(inputs[0].value || 0) * Number(inputs[1].value || 0); tr.querySelector('.product').textContent = Number.isFinite(product) ? product.toFixed(3) : '—'; hours += product; } total.textContent = Number.isFinite(hours) ? `リードタイム: ${(hours / 24).toFixed(3)} 日` : ''; }
  for (const r of data) {
    const tr = document.createElement('tr'); tr.dataset.op = r.op_id; cell(tr, r.step_num); cell(tr, r.op_id);
    for (const value of [r.raw_hours, r.x_factor]) { const td = document.createElement('td'), input = document.createElement('input'); input.type = 'number'; input.step = 'any'; input.min = '0'; input.value = value ?? ''; input.disabled = currentIdentity.user.save_authority_flag !== 1; input.addEventListener('input', recalc); td.append(input); tr.append(td); }
    cell(tr, '').className = 'product'; cell(tr, r.update_user_name); cell(tr, r.update_time); p.rows.append(tr);
  }
  if(data.length)recalc(); else total.textContent='';
}
productionPages.leadtimesetting.save.addEventListener('click', async () => {
  const p = productionPages.leadtimesetting; if (!p.loaded || !p.form.reportValidity()) return;
  const rows = [...p.rows.children].map(tr => { const inputs = tr.querySelectorAll('input'); const original = p.loaded.data.find(row => row.op_id === tr.dataset.op); return {op_id:tr.dataset.op, raw_hours:inputs[0].value || null, x_factor:inputs[1].value || null, original_raw_hours:original.raw_hours, original_x_factor:original.x_factor}; });
  if ([...p.rows.querySelectorAll('input')].some(input => !input.reportValidity())) return;
  if (!confirm('表示中の機種のリードタイムを更新しますか？')) return;
  setProductionBusy(p, true);
  try { const response = await fetch('/api/production/lead-setting', {method:'PUT', headers:{'Content-Type':'application/json'}, body:JSON.stringify({...p.loaded.filter, rows})}); if (!response.ok) throw new Error(await response.text()); for (const row of rows) { const original = p.loaded.data.find(item => item.op_id === row.op_id); original.raw_hours = row.raw_hours; original.x_factor = row.x_factor; } p.message.textContent = '保存しました。再検索すると更新日時を確認できます。'; }
  catch (error) { p.message.textContent = error.message || '保存できませんでした。'; } finally { setProductionBusy(p, false); }
});
function renderForecast(p, data) {
  for (const r of data) {
    const tr = document.createElement('tr'); tr.dataset.pd = r.pd_id; cell(tr, r.design_rule_id); cell(tr, r.pd_category); cell(tr, r.pd_id);
    for (const value of r.months) { const td = document.createElement('td'), input = document.createElement('input'); input.type = 'number'; input.step = '1'; input.min = '0'; input.max = '2147483647'; input.value = value ?? ''; input.disabled = currentIdentity.user.save_authority_flag !== 1; input.addEventListener('input', () => { tr.dataset.changed = '1'; }); td.append(input); tr.append(td); }
    p.rows.append(tr);
  }
}
// 編集された機種だけを送信し、検索時の投入数も競合検出用に渡す。
productionPages.wfforecastmaster.save.addEventListener('click', async () => {
  const p = productionPages.wfforecastmaster; if (!p.loaded) return;
  const changed = [...p.rows.querySelectorAll('tr[data-changed="1"]')];
  if (!changed.length) { p.message.textContent = '変更された機種はありません。'; return; }
  if (changed.some(tr => [...tr.querySelectorAll('input')].some(input => !input.reportValidity()))) return;
  const rows = changed.map(tr => ({pd_id:tr.dataset.pd, original_months:p.loaded.data.find(row => row.pd_id === tr.dataset.pd).months, months:[...tr.querySelectorAll('input')].map(input => input.value === '' ? null : Number(input.value))}));
  if (!confirm(`${rows.length} 機種の月別投入数を更新しますか？`)) return;
  setProductionBusy(p, true);
  try { const response = await fetch('/api/production/forecast', {method:'PUT', headers:{'Content-Type':'application/json'}, body:JSON.stringify({...p.loaded.filter, rows})}); if (!response.ok) throw new Error(await response.text()); for (const tr of changed) delete tr.dataset.changed; for (const row of rows) p.loaded.data.find(item => item.pd_id === row.pd_id).months = row.months; p.message.textContent = '変更を保存しました。'; }
  catch (error) { p.message.textContent = error.message || '保存できませんでした。'; } finally { setProductionBusy(p, false); }
});

// Excel 取込は画面に反映し、既存の保存処理で権限と競合を確認する。
for (const [path, endpoint] of [['leadtimesetting', 'lead-setting'], ['wfforecastmaster', 'forecast']]) {
  const p = productionPages[path];
  p.excelExport.addEventListener('click', async () => {
    if (!p.loaded) return;
    if ([...p.rows.querySelectorAll('input')].some(input => !input.reportValidity())) return;
    const rows = [...p.rows.children].map(tr => {
      const inputs = [...tr.querySelectorAll('input')];
      if (path === 'leadtimesetting') return { op_id: tr.dataset.op, raw_hours: inputs[0].value || null, x_factor: inputs[1].value || null };
      const original = p.loaded.data.find(row => row.pd_id === tr.dataset.pd);
      return { pd_id: tr.dataset.pd, design_rule_id: original.design_rule_id, pd_category: original.pd_category, months: inputs.map(input => input.value === '' ? null : Number(input.value)) };
    });
    setProductionBusy(p, true);
    try {
      const response = await fetch(`/api/production/${endpoint}/excel`, { method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify({...p.loaded.filter, rows}) });
      if (!response.ok) throw new Error(await response.text());
      const url = URL.createObjectURL(await response.blob()); const link = document.createElement('a'); link.href = url; link.download = endpoint === 'forecast' ? 'wf_forecast.xlsx' : 'lead_time_setting.xlsx'; link.click(); setTimeout(() => URL.revokeObjectURL(url), 1000);
      p.message.textContent = 'Excel を出力しました。';
    } catch (error) { p.message.textContent = error.message || 'Excel を出力できませんでした。'; }
    finally { setProductionBusy(p, false); }
  });
  p.excelFile.addEventListener('change', async () => {
    const file = p.excelFile.files[0]; if (!file || !p.loaded) return;
    const sequence = p.sequence; setProductionBusy(p, true); p.message.textContent = 'Excel を確認中…';
    try {
      const body = new FormData(); body.append('file', file);
      const response = await fetch(`/api/production/${endpoint}/excel/preview`, { method:'POST', body });
      if (!response.ok) throw new Error(await response.text());
      const data = await response.json(); if (sequence !== p.sequence || !p.loaded) return;
      const filter = p.loaded.filter;
      if (data.line_id !== filter.line_id || data.sb_id !== filter.sb_id || (path === 'leadtimesetting' && data.pd_id !== filter.pd_id)) throw new Error('Excel のライン・工程・機種が検索条件と一致しません。');
      const rowKey = path === 'leadtimesetting' ? 'op_id' : 'pd_id';
      const tableKey = path === 'leadtimesetting' ? 'op' : 'pd';
      const byKey = new Map(data.rows.map(row => [row[rowKey], row]));
      if (byKey.size !== p.rows.children.length || [...p.rows.children].some(tr => !byKey.has(tr.dataset[tableKey]))) throw new Error('Excel の工程または機種が検索結果と一致しません。再検索してから出力したファイルを使用してください。');
      if (!confirm(`Excel の ${data.rows.length} 件を画面に反映します。編集中の値は置き換わります。よろしいですか？`)) { p.message.textContent = 'Excel の反映をキャンセルしました。'; return; }
      for (const tr of p.rows.children) {
        const row = byKey.get(tr.dataset[tableKey]); const inputs = [...tr.querySelectorAll('input')];
        const values = path === 'leadtimesetting' ? [row.raw_hours, row.x_factor] : row.months;
        inputs.forEach((input, index) => { input.value = values[index] ?? ''; input.dispatchEvent(new Event('input')); });
      }
      p.message.textContent = 'Excel を画面に反映しました。内容を確認して更新してください。';
    } catch (error) { if (sequence === p.sequence) p.message.textContent = error.message || 'Excel を読み込めませんでした。'; }
    finally { p.excelFile.value = ''; if (sequence === p.sequence) setProductionBusy(p, false); }
  });
}
