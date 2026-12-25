// 装置マスタとレシピ設定の検索・編集画面を管理する。
const wpDetail = document.querySelector('#wp-detail'), wpEdit = document.querySelector('#wp-edit'), wpProperty = document.querySelector('#wp-property'), wpPowers = document.querySelector('#wp-powers'), wpEditMessage = document.querySelector('#wp-edit-message');
let wpOriginal = null, wpChoices = [], wpRequest = 0, wpBatchMode = false, wpBatchItems = [];
const wpCategoryEdit = document.querySelector('#wp-category-edit'), wpCategorySave = document.querySelector('#wp-category-save'), wpCategoryCancel = document.querySelector('#wp-category-cancel');
function setWpBatchMode(enabled) {
  wpBatchMode = enabled; wpCategoryEdit.hidden = enabled; wpCategorySave.hidden = !enabled; wpCategoryCancel.hidden = !enabled;
  for (const input of form.querySelectorAll('input,select,button')) input.disabled = enabled;
  wpDetail.hidden = true; wpOriginal = null;
}
wpCategoryEdit.addEventListener('click', () => { if (!wpBatchItems.length) return; setWpBatchMode(true); search(); });
wpCategoryCancel.addEventListener('click', () => { setWpBatchMode(false); search(); });
// 一括編集は現在のページで変更された装置だけを対象にする。
wpCategorySave.addEventListener('click', async () => {
  if (!wpBatchMode) return;
  const changes = [];
  [...rows.children].forEach((tr, index) => {
    const item = wpBatchItems[index], original = {wp_id:item.wp_id, wp_pj_name:item.wp_pj_name, wp_category:item.wp_category, op_area:item.op_area};
    const edited = {wp_id:item.wp_id}; for (const key of ['wp_pj_name','wp_category','op_area']) edited[key] = tr.querySelector(`input[name="${key}"]`).value.trim() || null;
    if (['wp_pj_name','wp_category','op_area'].some(key => edited[key] !== original[key])) changes.push({original,edited});
  });
  if (!changes.length) { message.textContent = '変更された装置はありません。'; return; }
  if (changes.some(change => ['wp_pj_name','wp_category','op_area'].some(key => !change.edited[key]))) { message.textContent = '変更する装置の PCDT 装置名・カテゴリ・エリアを入力してください。'; return; }
  if (!confirm(`${changes.length} 件の装置のカテゴリ情報を更新しますか？`)) return;
  wpCategorySave.disabled = true; wpCategoryCancel.disabled = true; for (const input of rows.querySelectorAll('input')) input.disabled = true;
  try { const response = await fetch('/api/equipment/categories', {method:'PUT',headers:{'Content-Type':'application/json'},body:JSON.stringify({rows:changes})}); if (!response.ok) throw new Error(await response.text()); setWpBatchMode(false); await search(); message.textContent = 'カテゴリ情報を更新しました。'; }
  catch (error) { message.textContent = error.message || '更新できませんでした。'; }
  finally { wpCategorySave.disabled = false; wpCategoryCancel.disabled = false; for (const input of rows.querySelectorAll('input')) input.disabled = false; }
});
async function openWp() {
  setWpBatchMode(false); wpCategoryEdit.disabled = currentIdentity.user.save_authority_flag !== 1; wpOriginal = null; wpDetail.hidden = true; const request = ++wpRequest;
  try { const response = await fetch('/api/equipment/choices'); if (!response.ok) throw new Error(); const choices = await response.json(); if (request !== wpRequest) return; wpChoices = choices; options(form.elements.line_id, choices.map(x => x.line_id), 'すべて', lineNames); options(form.elements.sb_id, [], 'すべて'); }
  catch { message.textContent = '装置の検索条件を取得できませんでした。'; }
}
form.elements.line_id.addEventListener('change', () => { const line = form.elements.line_id.value; options(form.elements.sb_id, wpChoices.filter(x => !line || x.line_id === line).map(x => x.sb_id), 'すべて', processNames); });
form.addEventListener('reset', () => { options(form.elements.sb_id, [], 'すべて'); wpDetail.hidden = true; wpOriginal = null; ++wpRequest; });
// 装置を選択し、基本情報と資産・待機用力を読み込む。
async function selectWp(id) {
  const request = ++wpRequest; wpDetail.hidden = false; wpOriginal = null; wpEditMessage.textContent = '読み込み中…'; document.querySelector('#wp-save').disabled = true;
  try {
    const response = await fetch('/api/equipment/' + encodeURIComponent(id)); if (!response.ok) throw new Error(await response.text());
    const data = await response.json(); if (request !== wpRequest) return; wpOriginal = data;
    for (const key of ['wp_id','wp_name','wp_pj_name','use_flag','failure_rate','wp_category','sub_wp_category','op_area','layout_id','manufacture','model','update_time']) {
      const input = wpEdit.elements[key]; const value = data.wp[key] ?? '';
      if (input.tagName === 'SELECT' && value !== '' && ![...input.options].some(o => o.value === String(value))) input.add(new Option(value, value));
      input.value = value; if (!input.readOnly) input.disabled = currentIdentity.user.save_authority_flag !== 1;
    }
    wpEdit.elements.update_user_name.value = data.update_user_name ?? '';
    for (const key of ['property_id','year','property_name','value_wp']) { wpProperty.elements[key].value = data.property?.[key] ?? ''; wpProperty.elements[key].disabled = currentIdentity.user.save_authority_flag !== 1; }
    wpPowers.replaceChildren();
    for (const power of data.powers) { const tr = document.createElement('tr'); cell(tr, power.pu_num); cell(tr, power.pu_name); cell(tr, power.pu_unit); const td = document.createElement('td'), input = document.createElement('input'); input.type = 'number'; input.min = '0'; input.step = 'any'; input.value = power.value ?? ''; input.disabled = currentIdentity.user.save_authority_flag !== 1; td.append(input); tr.append(td); wpPowers.append(tr); }
    document.querySelector('#wp-save').disabled = currentIdentity.user.save_authority_flag !== 1; wpEditMessage.textContent = '';
    wpDetail.scrollIntoView({behavior:'smooth',block:'start'});
  } catch (error) { if (request === wpRequest) wpEditMessage.textContent = error.message || '装置情報を取得できませんでした。'; }
}
document.querySelector('#wp-close').addEventListener('click', () => { ++wpRequest; wpDetail.hidden = true; wpOriginal = null; });
// 検索時と編集後の両方を送信し、サーバー側で同時更新を検出する。
document.querySelector('#wp-save').addEventListener('click', async () => {
  if (!wpOriginal || !wpEdit.reportValidity() || !wpProperty.reportValidity() || [...wpPowers.querySelectorAll('input')].some(input => !input.reportValidity())) return;
  const edited = structuredClone(wpOriginal);
  for (const key of ['wp_pj_name','failure_rate','wp_category','sub_wp_category','op_area','layout_id','manufacture','model']) edited.wp[key] = wpEdit.elements[key].value.trim() || null;
  edited.wp.use_flag = Number(wpEdit.elements.use_flag.value);
  const propertyId = wpProperty.elements.property_id.value.trim();
  if (wpOriginal.property && !propertyId) { wpEditMessage.textContent = '既存のプロパティ ID は空にできません。'; return; }
  if (propertyId) { const year = wpProperty.elements.year.value; if (!year) { wpEditMessage.textContent = '資産の年度を入力してください。'; return; } edited.property = {property_id:propertyId, year:Number(year), property_name:wpProperty.elements.property_name.value.trim() || null, value_wp:wpProperty.elements.value_wp.value || null}; }
  else if ([wpProperty.elements.year.value, wpProperty.elements.property_name.value, wpProperty.elements.value_wp.value].some(Boolean)) { wpEditMessage.textContent = '資産を入力する場合はプロパティ ID と年度が必要です。'; return; }
  edited.powers.forEach((power, i) => { power.value = wpPowers.children[i].querySelector('input').value || null; });
  if (!confirm(`装置「${edited.wp.wp_id}」を更新しますか？`)) return;
  const button = document.querySelector('#wp-save'); button.disabled = true;
  try { const response = await fetch('/api/equipment/' + encodeURIComponent(edited.wp.wp_id), {method:'PUT',headers:{'Content-Type':'application/json'},body:JSON.stringify({original:wpOriginal,edited})}); if (!response.ok) throw new Error(await response.text()); await selectWp(edited.wp.wp_id); wpEditMessage.textContent = '更新しました。'; search(); }
  catch (error) { wpEditMessage.textContent = error.message || '更新できませんでした。'; button.disabled = false; }
});

const recipeSearch = document.querySelector('#recipe-search'), recipeEdit = document.querySelector('#recipe-edit'), recipeMessage = document.querySelector('#recipe-message'), recipeDetail = document.querySelector('#recipe-detail'), recipeCount = document.querySelector('#recipe-count');
let recipeChoices = [], recipeOriginal = null, recipeRequest = 0;
const recipeKeys = ['line_id','sb_id','op_area','wp_id','recipe_id'];
// ライン → 工程 → エリア → 装置 → レシピの順に候補を絞る。
function recipeOptions(index) {
  const matched = recipeChoices.filter(choice => recipeKeys.slice(0,index).every(key => choice[key] === recipeSearch.elements[key].value));
  const key = recipeKeys[index], values = matched.map(choice => choice[key]);
  if (key === 'wp_id') { const names = {}; for (const choice of matched) names[choice.wp_id] = choice.wp_name || choice.wp_id; options(recipeSearch.elements[key], values, '選択してください', names); }
  else options(recipeSearch.elements[key], values, '選択してください', key === 'sb_id' ? processNames : key === 'line_id' ? lineNames : null);
}
async function openRecipe() {
  const request = ++recipeRequest; recipeOriginal = null; recipeDetail.hidden = true; recipeCount.textContent = ''; recipeMessage.textContent = ''; recipeSearch.reset();
  for (const key of recipeKeys) options(recipeSearch.elements[key], [], '選択してください');
  try { const response = await fetch('/api/recipes/choices'); if (!response.ok) throw new Error('レシピの検索条件を取得できませんでした。'); const choices = await response.json(); if (request !== recipeRequest) return; recipeChoices = choices; recipeOptions(0); }
  catch (error) { if (request === recipeRequest) recipeMessage.textContent = error.message; }
}
recipeKeys.forEach((key, index) => recipeSearch.elements[key].addEventListener('change', () => { ++recipeRequest; recipeOriginal = null; recipeDetail.hidden = true; recipeCount.textContent = ''; recipeMessage.textContent = ''; for (let i = index + 1; i < recipeKeys.length; i++) options(recipeSearch.elements[recipeKeys[i]], [], '選択してください'); if (index + 1 < recipeKeys.length && recipeSearch.elements[key].value) recipeOptions(index + 1); }));
recipeSearch.addEventListener('submit', async event => {
  event.preventDefault(); const request = ++recipeRequest; recipeOriginal = null; recipeDetail.hidden = true; recipeCount.textContent = ''; recipeMessage.textContent = '読み込み中…';
  const params = new URLSearchParams(Object.fromEntries(['sb_id','wp_id','recipe_id'].map(key => [key, recipeSearch.elements[key].value])));
  try {
    const response = await fetch('/api/recipes/detail?' + params); if (!response.ok) throw new Error(await response.text()); const data = await response.json(); if (request !== recipeRequest) return; recipeOriginal = data.recipe;
    for (const key of ['raw_proc_time','proc_interval_time','lot_size','batch_size','thickness','rf_time']) { recipeEdit.elements[key].value = data.recipe[key] ?? ''; recipeEdit.elements[key].disabled = currentIdentity.user.save_authority_flag !== 1; }
    recipeEdit.querySelector('button').disabled = currentIdentity.user.save_authority_flag !== 1;
    document.querySelector('#recipe-update-info').textContent = `更新者: ${data.recipe.update_user_name || '—'}　更新日時: ${data.recipe.update_time || '—'}`;
    for (const [selector, items, keys] of [['#recipe-materials',data.materials,['number','code','value']], ['#recipe-powers',data.powers,['number','value']]]) { const tbody = document.querySelector(selector); tbody.replaceChildren(); for (const item of items) { const tr = document.createElement('tr'); for (const key of keys) cell(tr, item[key]); tbody.append(tr); } }
    recipeCount.textContent = '1 件'; recipeDetail.hidden = false; recipeMessage.textContent = '';
  } catch (error) { if (request === recipeRequest) recipeMessage.textContent = error.message || '検索できませんでした。'; }
});
recipeEdit.addEventListener('submit', async event => {
  event.preventDefault(); if (!recipeOriginal || !recipeEdit.reportValidity()) return; const edited = structuredClone(recipeOriginal);
  for (const key of ['raw_proc_time','proc_interval_time','thickness','rf_time']) edited[key] = recipeEdit.elements[key].value || null;
  for (const key of ['lot_size','batch_size']) edited[key] = recipeEdit.elements[key].value === '' ? null : Number(recipeEdit.elements[key].value);
  if (!confirm(`レシピ「${edited.recipe_id}」を更新しますか？`)) return;
  const button = recipeEdit.querySelector('button'); button.disabled = true;
  try { const response = await fetch('/api/recipes/detail', {method:'PUT',headers:{'Content-Type':'application/json'},body:JSON.stringify({original:recipeOriginal,edited})}); if (!response.ok) throw new Error(await response.text()); recipeMessage.textContent = '更新しました。再検索してください。'; recipeOriginal = null; }
  catch (error) { recipeMessage.textContent = error.message || '更新できませんでした。'; button.disabled = false; }
});
