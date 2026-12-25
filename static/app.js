// ログイン、メニュー、ユーザー・ロール・メニュー管理と装置一覧の画面制御。
const form = document.querySelector('#search');
const rows = document.querySelector('#rows');
const message = document.querySelector('#message');
const count = document.querySelector('#count');
const page = document.querySelector('#page');
const prev = document.querySelector('#prev');
const next = document.querySelector('#next');
const loginView = document.querySelector('#login-view');
const appView = document.querySelector('#app-view');
const loginForm = document.querySelector('#login-form');
const loginError = document.querySelector('#login-error');
let offset = 0, requestId = 0, activeFilters = new URLSearchParams(), currentIdentity = null, editingRole = null;
const homeGroups = [
  { title: '製造設定', description: '処理時間、リードタイムや投入数を確認します。', paths: ['production-gantt','opprocesstime','wpprocesstime','pdrawprocesstime','processtimestats','leadtimelist','leadtimesetting','wfforecastmaster'] },
  { title: '装置設定', description: '装置・レシピ・用力の情報を確認します。', paths: ['wpmaster','recipesetting','powerusage'] },
  { title: 'コスト集計', description: '機種、材料、装置のコストを集計します。', paths: ['costpd','materialcostbudget','materialcostresult','wpmaintebudget'] },
  { title: 'マスタ管理', description: '単価、ユーザー、ロール、メニューを管理します。', paths: ['paymentucplusmaster','usermaster','rolemaster','menumaster','rolemenumaster'] }
];
const supportedPages = new Set(homeGroups.flatMap(group => group.paths));
function showLogin() {
  requestId++; loginView.hidden = false; appView.hidden = true; document.querySelector('#account').hidden = true;
  rows.replaceChildren(); loginForm.reset();
}
// ロールに割り当てられたメニューを親子関係に沿って表示する。
function renderMenu(menus) {
  const nav = document.querySelector('#menu'); nav.replaceChildren();
  const home = document.createElement('a'); home.href = '#home'; home.textContent = 'ホーム'; home.addEventListener('click', event => { event.preventDefault(); openPage('home'); }); nav.append(home);
  const ids = new Set(menus.map(m => m.menu_id));
  const seen = new Set();
  function add(menu, container) {
    if (seen.has(menu.menu_id)) return;
    seen.add(menu.menu_id);
    if (menu.path === '/') return;
    const children = menus.filter(m => m.parent_menu_id === menu.menu_id);
    const item = document.createElement(children.length ? 'details' : 'div');
    if (children.length) item.open = true;
    const path = (menu.path || '').replace(/^\/+|\/+$/g, '').toLowerCase();
    const enabled = supportedPages.has(path);
    const label = document.createElement(children.length ? 'summary' : enabled ? 'a' : 'span');
    label.textContent = menu.menu_name;
    if (enabled && !children.length) { label.href = '#'+path; label.addEventListener('click', event => { event.preventDefault(); openPage(path); }); }
    else if (!children.length) { label.className = 'unavailable'; label.title = '移植準備中'; label.append('（準備中）'); }
    item.append(label); container.append(item);
    if (path === 'production-gantt' && enabled && !children.length) { for (const [target,title] of [['equipment-gantt','装置ガントチャート'],['equipment-utilization','装置稼働状況']]) { const link=document.createElement('a'); link.href='#'+target; link.textContent=title; link.addEventListener('click',event=>{event.preventDefault();openPage(target);}); container.append(link); } }
    for (const child of children) add(child, item);
  }
  for (const menu of menus) if (!menu.parent_menu_id || !ids.has(menu.parent_menu_id)) add(menu, nav);
  for (const menu of menus) if (!seen.has(menu.menu_id)) add(menu, nav);
  if (!menus.length) nav.textContent = '利用できるメニューはありません。';
}
// ホームにはログイン中のロールに割り当てられた実装済み画面だけを表示する。
function renderHome(identity) {
  document.querySelector('#home-user-name').textContent = identity.user.user_name;
  document.querySelector('#home-role').textContent = identity.user.role_name;
  const sections = document.querySelector('#home-sections'); sections.replaceChildren();
  for (const group of homeGroups) {
    const available = identity.menus.filter(menu => menu.path && group.paths.includes(menu.path.replace(/^\/+|\/+$/g, '').toLowerCase()));
    if (!available.length) continue;
    const section = document.createElement('section'); section.className = 'home-card';
    const title = document.createElement('h3'); title.textContent = group.title;
    const description = document.createElement('p'); description.textContent = group.description;
    const links = document.createElement('div'); links.className = 'home-links';
    for (const menu of available) {
      const path = menu.path.replace(/^\/+|\/+$/g, '').toLowerCase();
      const link = document.createElement('a'); link.href = '#' + path; link.textContent = menu.menu_name;
      const arrow = document.createElement('span'); arrow.textContent = '→'; arrow.setAttribute('aria-hidden', 'true'); link.append(arrow);
      link.addEventListener('click', event => { event.preventDefault(); openPage(path); }); links.append(link);
    }
    if (available.some(menu => menu.path.replace(/^\/+|\/+$/g, '').toLowerCase() === 'production-gantt')) { const link=document.createElement('a'); link.href='#equipment-gantt'; link.textContent='装置ガントチャート'; const arrow=document.createElement('span'); arrow.textContent='→'; arrow.setAttribute('aria-hidden','true'); link.append(arrow); link.addEventListener('click',event=>{event.preventDefault();openPage('equipment-gantt');}); links.append(link); }
    if (available.some(menu => menu.path.replace(/^\/+|\/+$/g, '').toLowerCase() === 'production-gantt')) { const link=document.createElement('a'); link.href='#equipment-utilization'; link.textContent='装置稼働状況'; const arrow=document.createElement('span'); arrow.textContent='→'; arrow.setAttribute('aria-hidden','true'); link.append(arrow); link.addEventListener('click',event=>{event.preventDefault();openPage('equipment-utilization');}); links.append(link); }
    section.append(title, description, links); sections.append(section);
  }
  document.querySelector('#home-empty').hidden = sections.children.length !== 0;
}
function showApp(identity) {
  currentIdentity = identity;
  loginView.hidden = true; appView.hidden = false; document.querySelector('#account').hidden = false;
  document.querySelector('#user-name').textContent = identity.user.user_name;
  renderMenu(identity.menus);
  renderHome(identity);
  openPage('home');
}
function openPage(path, parameters = null) {
  // SPA の画面切替は URL 遷移を伴わないため、画面表示をサーバーに通知する。
  fetch('/api/page-view', {method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify({page:path})}).catch(() => {});
  document.querySelector('#no-page').hidden = true;
  document.querySelector('#home-view').hidden = path !== 'home';
  for (const [id, name] of [['wp-view','wpmaster'], ['role-view','rolemaster'], ['user-view','usermaster'], ['menu-view','menumaster'], ['role-menu-view','rolemenumaster'], ['lead-list-view','leadtimelist'], ['lead-setting-view','leadtimesetting'], ['forecast-view','wfforecastmaster'], ['recipe-view','recipesetting'], ['unit-price-view','paymentucplusmaster'], ['product-cost-view','costpd']]) document.getElementById(id).hidden = path !== name;
  document.querySelector('#cost-view').hidden = !['materialcostbudget','materialcostresult','wpmaintebudget'].includes(path);
  document.querySelector('#op-process-view').hidden = path !== 'opprocesstime';
  document.querySelector('#wp-process-view').hidden = path !== 'wpprocesstime';
  document.querySelector('#pd-process-view').hidden = path !== 'pdrawprocesstime';
  document.querySelector('#gantt-view').hidden = path !== 'production-gantt';
  document.querySelector('#equipment-gantt-view').hidden = path !== 'equipment-gantt';
  document.querySelector('#equipment-utilization-view').hidden = path !== 'equipment-utilization';
  document.querySelector('#power-usage-view').hidden = path !== 'powerusage';
  document.querySelector('#process-time-stats-view').hidden = path !== 'processtimestats';
  if (path === 'home') return;
  if (path === 'equipment-utilization') openEquipmentUtilization(); else if (path === 'processtimestats') openProcessTimeStats(); else if (path === 'powerusage') openPowerUsage(); else if (path === 'equipment-gantt') openEquipmentGantt(parameters); else if (path === 'production-gantt') openGantt(); else if (path === 'pdrawprocesstime') openPdProcess(); else if (path === 'wpprocesstime') openWpProcess(); else if (path === 'opprocesstime') openOpProcess(); else if (path === 'costpd') openProductCost(); else if (path === 'wpmaster') { form.reset(); openWp(); } else if (path === 'paymentucplusmaster') openUnitPrice(); else if (path === 'rolemaster') { resetRole(); loadRoles(); } else if (path === 'usermaster') { resetUser(); loadUsers(); } else if (path === 'menumaster') { resetMenu(); loadMenus(); } else if (path === 'rolemenumaster') loadRoleMenus(); else if (path === 'recipesetting') openRecipe(); else if (['materialcostbudget','materialcostresult','wpmaintebudget'].includes(path)) openCost(path); else openProduction(path);
}
const menuForm = document.querySelector('#menu-form'), menuRows = document.querySelector('#menu-rows'), menuMessage = document.querySelector('#menu-message'), menuDelete = document.querySelector('#menu-delete');
let editingMenu = null, availableMenus = [];
function resetMenu() { menuForm.querySelector('button[type=submit]').textContent = '登録'; editingMenu = null; menuForm.reset(); menuForm.elements.menu_id.disabled = false; menuDelete.hidden = true; menuMessage.textContent = ''; }
async function loadMenus() {
  menuRows.replaceChildren();
  try {
    const response = await fetch('/api/menus'); if (!response.ok) throw new Error('メニュー一覧を取得できませんでした。');
    availableMenus = await response.json(); const parents = menuForm.elements.parent_menu_id; parents.replaceChildren(new Option('なし', ''));
    for (const m of availableMenus.filter(m => m.is_group === 1)) parents.add(new Option(m.menu_name + ' (' + m.menu_id + ')', m.menu_id));
    for (const m of availableMenus) {
      const tr = document.createElement('tr');
      for (const value of [m.menu_id, m.menu_name, m.path, m.icon, m.sort_order, m.is_group ? 'グループ' : '通常', m.parent_menu_id]) { const td = document.createElement('td'); td.textContent = value ?? '—'; tr.append(td); }
      const td = document.createElement('td'), button = document.createElement('button'); button.type = 'button'; button.className = 'secondary'; button.textContent = '選択';
      button.addEventListener('click', () => { editingMenu = m.menu_id; menuForm.querySelector('button[type=submit]').textContent = '更新'; for (const key of ['menu_id','menu_name','path','icon','sort_order','is_group','parent_menu_id']) menuForm.elements[key].value = m[key] ?? ''; menuForm.elements.menu_id.disabled = true; menuDelete.hidden = currentIdentity.user.save_authority_flag !== 1; menuMessage.textContent = ''; });
      td.append(button); tr.append(td); menuRows.append(tr);
    }
    menuForm.querySelector('button[type=submit]').disabled = currentIdentity.user.save_authority_flag !== 1;
  } catch (error) { menuMessage.textContent = error.message; }
}
menuForm.addEventListener('submit', async event => {
  event.preventDefault(); const body = Object.fromEntries(['menu_id','menu_name','path','icon','parent_menu_id'].map(key => [key, menuForm.elements[key].value.trim()]));
  body.path ||= null; body.icon ||= null; body.parent_menu_id ||= null; body.sort_order = Number(menuForm.elements.sort_order.value); body.is_group = Number(menuForm.elements.is_group.value);
  if (!confirm(`メニュー「${body.menu_id}」を保存しますか？`)) return;
  try { const response = await fetch('/api/menus' + (editingMenu ? '/' + encodeURIComponent(editingMenu) : ''), { method: editingMenu ? 'PUT' : 'POST', headers: {'Content-Type':'application/json'}, body: JSON.stringify(body) }); if (!response.ok) throw new Error(await response.text()); resetMenu(); await loadMenus(); menuMessage.textContent = '保存しました。メニュー表示の反映には再ログインしてください。'; }
  catch (error) { menuMessage.textContent = error.message || '保存できませんでした。'; }
});
document.querySelector('#menu-new').addEventListener('click', resetMenu);
menuDelete.addEventListener('click', async () => {
  if (!editingMenu || !confirm(`メニュー「${editingMenu}」を削除しますか？`)) return;
  try { const response = await fetch('/api/menus/' + encodeURIComponent(editingMenu), { method: 'DELETE', headers: {'Content-Type':'application/json'}, body: '{}' }); if (!response.ok) throw new Error(await response.text()); resetMenu(); await loadMenus(); menuMessage.textContent = '削除しました。'; }
  catch (error) { menuMessage.textContent = error.message || '削除できませんでした。'; }
});
// ロールを切り替えたときは、割り当ての取得が完了するまで保存を無効にする。
const roleMenuForm = document.querySelector('#role-menu-form'), roleMenuList = document.querySelector('#role-menu-list'), roleMenuMessage = document.querySelector('#role-menu-message');
let roleMenuData = [], roleMenuRequest = 0, roleMenuReady = false;
async function loadRoleMenus() {
  roleMenuRequest++; roleMenuReady = false; roleMenuForm.querySelector('button').disabled = true; roleMenuList.replaceChildren(); roleMenuMessage.textContent = ''; roleMenuForm.elements.role.replaceChildren(new Option('選択してください', ''));
  try {
    const response = await fetch('/api/role-menu/options'); if (!response.ok) throw new Error('ロールとメニューを取得できませんでした。');
    const data = await response.json(); roleMenuData = data.menus;
    for (const role of data.roles) roleMenuForm.elements.role.add(new Option(role.role_name + (role.description ? ` (${role.description})` : ''), role.role_name));
  } catch (error) { roleMenuMessage.textContent = error.message; }
}
roleMenuForm.elements.role.addEventListener('change', async () => {
  const name = roleMenuForm.elements.role.value, request = ++roleMenuRequest; roleMenuReady = false; roleMenuForm.querySelector('button').disabled = true; roleMenuList.replaceChildren(); roleMenuMessage.textContent = '';
  if (!name) return;
  try {
    const response = await fetch('/api/role-menu/' + encodeURIComponent(name)); if (!response.ok) throw new Error('割り当てを取得できませんでした。');
    const ids = new Set(await response.json()); if (request !== roleMenuRequest) return;
    for (const m of roleMenuData) { const label = document.createElement('label'), input = document.createElement('input'), text = document.createElement('span'); input.type = 'checkbox'; input.value = m.menu_id; input.checked = ids.has(m.menu_id); input.disabled = currentIdentity.user.save_authority_flag !== 1; text.textContent = `${m.is_group ? '[Group] ' : ''}${m.menu_name} (${m.menu_id})`; label.append(input, text); roleMenuList.append(label); }
    const known = new Set(roleMenuData.map(m => m.menu_id));
    for (const id of ids) if (!known.has(id)) { const label = document.createElement('label'), input = document.createElement('input'), text = document.createElement('span'); input.type = 'checkbox'; input.value = id; input.checked = true; input.disabled = currentIdentity.user.save_authority_flag !== 1; text.textContent = `メニューマスタにない割り当て (${id})`; label.append(input, text); roleMenuList.append(label); roleMenuMessage.textContent = 'メニューマスタにない既存の割り当てがあります。チェックしたまま更新すると維持され、外すと削除されます。'; }
    roleMenuReady = true; roleMenuForm.querySelector('button').disabled = currentIdentity.user.save_authority_flag !== 1;
  } catch (error) { if (request === roleMenuRequest) roleMenuMessage.textContent = error.message; }
});
roleMenuForm.addEventListener('submit', async event => {
  event.preventDefault(); const name = roleMenuForm.elements.role.value; if (!name || !roleMenuReady || !confirm(`ロール「${name}」のメニュー割り当てを更新しますか？`)) return;
  const menu_ids = [...roleMenuList.querySelectorAll('input:checked')].map(input => input.value);
  const button = roleMenuForm.querySelector('button'), inputs = [...roleMenuList.querySelectorAll('input')]; button.disabled = true; roleMenuForm.elements.role.disabled = true; inputs.forEach(input => { input.disabled = true; }); roleMenuMessage.textContent = '更新中…';
  try { const response = await fetch('/api/role-menu/' + encodeURIComponent(name), { method: 'PUT', headers: {'Content-Type':'application/json'}, body: JSON.stringify({menu_ids}) }); if (!response.ok) throw new Error(await response.text()); roleMenuMessage.textContent = '更新しました。メニュー表示の反映には再ログインしてください。'; }
  catch (error) { roleMenuMessage.textContent = error.message || '更新できませんでした。'; }
  finally { roleMenuForm.elements.role.disabled = false; button.disabled = !roleMenuReady || currentIdentity.user.save_authority_flag !== 1; inputs.forEach(input => { input.disabled = currentIdentity.user.save_authority_flag !== 1; }); }
});
const userForm = document.querySelector('#user-form'), userRows = document.querySelector('#user-rows'), userMessage = document.querySelector('#user-message'), userDelete = document.querySelector('#user-delete');
let editingUser = null;
function resetUser() { userForm.querySelector('button[type=submit]').textContent = '登録'; editingUser = null; userForm.reset(); userForm.elements.user_id.disabled = false; userDelete.hidden = true; userMessage.textContent = ''; }
async function loadUsers() {
  userRows.replaceChildren();
  try {
    const [usersResponse, rolesResponse] = await Promise.all([fetch('/api/users'), fetch('/api/user-roles')]);
    if (!usersResponse.ok || !rolesResponse.ok) throw new Error('ユーザー一覧を取得できませんでした。');
    const [users, roles] = await Promise.all([usersResponse.json(), rolesResponse.json()]);
    userForm.elements.role_name.replaceChildren();
    for (const role of roles) { const option = document.createElement('option'); option.value = role.role_name; option.textContent = role.role_name + (role.description ? ` (${role.description})` : ''); userForm.elements.role_name.append(option); }
    for (const user of users) {
      const tr = document.createElement('tr');
      for (const value of [user.user_id, user.user_name, user.department, user.role_name]) { const td = document.createElement('td'); td.textContent = value ?? '—'; tr.append(td); }
      const td = document.createElement('td'), button = document.createElement('button'); button.type = 'button'; button.className = 'secondary'; button.textContent = '選択';
      button.addEventListener('click', () => { editingUser = user.user_id; userForm.querySelector('button[type=submit]').textContent = '更新'; for (const key of ['user_id', 'user_name', 'department', 'role_name']) userForm.elements[key].value = user[key] || ''; userForm.elements.user_id.disabled = true; userDelete.hidden = currentIdentity.user.save_authority_flag !== 1; userMessage.textContent = ''; });
      td.append(button); tr.append(td); userRows.append(tr);
    }
    userForm.querySelector('button[type=submit]').disabled = currentIdentity.user.save_authority_flag !== 1;
  } catch (error) { userMessage.textContent = error.message; }
}
userForm.addEventListener('submit', async event => {
  event.preventDefault(); const body = Object.fromEntries(['user_id', 'user_name', 'department', 'role_name'].map(key => [key, userForm.elements[key].value.trim()])); body.department ||= null;
  try { const response = await fetch('/api/users' + (editingUser ? '/' + encodeURIComponent(editingUser) : ''), { method: editingUser ? 'PUT' : 'POST', headers: {'Content-Type':'application/json'}, body: JSON.stringify(body) }); if (!response.ok) throw new Error(await response.text()); resetUser(); await loadUsers(); userMessage.textContent = '保存しました。'; }
  catch (error) { userMessage.textContent = error.message || '保存できませんでした。'; }
});
document.querySelector('#user-new').addEventListener('click', resetUser);
userDelete.addEventListener('click', async () => {
  if (!editingUser || !confirm(`ユーザー「${editingUser}」を削除しますか？`)) return;
  try { const response = await fetch('/api/users/' + encodeURIComponent(editingUser), { method: 'DELETE', headers: {'Content-Type':'application/json'}, body: '{}' }); if (!response.ok) throw new Error(await response.text()); resetUser(); await loadUsers(); userMessage.textContent = '削除しました。'; }
  catch (error) { userMessage.textContent = error.message || '削除できませんでした。'; }
});
const roleForm = document.querySelector('#role-form'), roleRows = document.querySelector('#role-rows'), roleMessage = document.querySelector('#role-message'), roleDelete = document.querySelector('#role-delete');
function resetRole() { roleForm.querySelector('button[type=submit]').textContent = '登録'; editingRole = null; roleForm.reset(); roleForm.elements.role_name.disabled = false; roleDelete.hidden = true; roleMessage.textContent = ''; }
async function loadRoles() {
  roleRows.replaceChildren();
  try {
    const response = await fetch('/api/roles'); if (!response.ok) throw new Error('ロール一覧を取得できませんでした。');
    const roles = await response.json();
    for (const role of roles) {
      const tr = document.createElement('tr');
      for (const value of [role.role_name, role.description, role.save_authority_flag === 1 ? 'あり' : 'なし']) { const td = document.createElement('td'); td.textContent = value ?? '—'; tr.append(td); }
      const td = document.createElement('td'), button = document.createElement('button'); button.type = 'button'; button.className = 'secondary'; button.textContent = '選択';
      button.addEventListener('click', () => { editingRole = role.role_name; roleForm.querySelector('button[type=submit]').textContent = '更新'; roleForm.elements.role_name.value = role.role_name; roleForm.elements.role_name.disabled = true; roleForm.elements.description.value = role.description || ''; roleForm.elements.save_authority_flag.value = role.save_authority_flag; roleDelete.hidden = currentIdentity.user.save_authority_flag !== 1; roleMessage.textContent = ''; }); td.append(button); tr.append(td); roleRows.append(tr);
    }
    roleForm.querySelector('button[type=submit]').disabled = currentIdentity.user.save_authority_flag !== 1;
  } catch (error) { roleMessage.textContent = error.message; }
}
roleForm.addEventListener('submit', async event => {
  event.preventDefault(); const body = { role_name: roleForm.elements.role_name.value.trim(), description: roleForm.elements.description.value.trim() || null, save_authority_flag: Number(roleForm.elements.save_authority_flag.value) };
  try { const response = await fetch('/api/roles' + (editingRole ? '/' + encodeURIComponent(editingRole) : ''), { method: editingRole ? 'PUT' : 'POST', headers: {'Content-Type':'application/json'}, body: JSON.stringify(body) }); if (!response.ok) throw new Error(await response.text()); resetRole(); await loadRoles(); roleMessage.textContent = '保存しました。'; }
  catch (error) { roleMessage.textContent = error.message || '保存できませんでした。'; }
});
document.querySelector('#role-new').addEventListener('click', resetRole);
roleDelete.addEventListener('click', async () => {
  if (!editingRole || !confirm(`ロール「${editingRole}」を削除しますか？`)) return;
  try { const response = await fetch('/api/roles/' + encodeURIComponent(editingRole), { method: 'DELETE', headers: {'Content-Type':'application/json'}, body: '{}' }); if (!response.ok) throw new Error(await response.text()); resetRole(); await loadRoles(); roleMessage.textContent = '削除しました。'; }
  catch (error) { roleMessage.textContent = error.message || '削除できませんでした。'; }
});
// 連続検索では requestId が古い応答を破棄し、最新の結果のみを表示する。
async function search() {
  const id = ++requestId;
  const params = new URLSearchParams(activeFilters); params.set('offset', offset);
  message.textContent = '読み込み中…'; rows.replaceChildren(); count.textContent = ''; prev.disabled = true; next.disabled = true;
  try {
    const response = await fetch('/api/wp?' + params);
    if (id !== requestId) return;
    if (response.status === 401) { showLogin(); return; }
    if (!response.ok) throw new Error(response.status === 403 ? '装置マスタの閲覧権限がありません。' : '装置一覧を取得できませんでした。');
    const data = await response.json(); if (id !== requestId) return;
    wpBatchItems = data.items;
    for (const item of data.items) {
      const tr = document.createElement('tr');
      for (const [key, value] of Object.entries({line_id:item.line_id, sb_id:item.sb_id, wp_id:item.wp_id, wp_name:item.wp_name, wp_pj_name:item.wp_pj_name, wp_category:item.wp_category, op_area:item.op_area, sub_wp_category:item.sub_wp_category, use_flag:item.use_flag === 1 ? '使用' : item.use_flag === 0 ? '未使用' : item.use_flag})) {
        const td = document.createElement('td');
        if (wpBatchMode && ['wp_pj_name','wp_category','op_area'].includes(key)) { const input = document.createElement('input'); input.name = key; input.value = value ?? ''; input.required = true; td.append(input); }
        else td.textContent = key === 'line_id' ? (lineNames[value] || value || '—') : key === 'sb_id' ? (processNames[value] || value || '—') : (value ?? '—'); tr.append(td);
      }
      const td = document.createElement('td'), button = document.createElement('button'); button.type = 'button'; button.className = 'secondary'; button.textContent = '詳細'; button.disabled = wpBatchMode; button.addEventListener('click', () => selectWp(item.wp_id)); td.append(button); tr.append(td);
      rows.append(tr);
    }
    message.textContent = data.items.length ? '' : '該当する装置はありません。'; count.textContent = `${data.items.length} 件表示`;
    page.textContent = `${Math.floor(offset / 100) + 1} ページ`; prev.disabled = wpBatchMode || offset === 0; next.disabled = wpBatchMode || !data.has_more;
  } catch (error) { if (id !== requestId) return; message.textContent = error.message || '通信に失敗しました。'; page.textContent = ''; prev.disabled = offset === 0; }
}
loginForm.addEventListener('submit', async event => {
  event.preventDefault(); loginError.textContent = ''; const button = loginForm.querySelector('button'); button.disabled = true;
  try {
    const response = await fetch('/api/login', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ user_id: loginForm.elements.user_id.value }) });
    if (response.status === 401) throw new Error('ユーザーが存在しないか、ロールが未設定です。');
    if (!response.ok) throw new Error('ログインできませんでした。');
    showApp(await response.json());
  } catch (error) { loginError.textContent = error.message || '通信に失敗しました。'; } finally { button.disabled = false; }
});
document.querySelector('#logout').addEventListener('click', async () => {
  try { const response = await fetch('/api/logout', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{}' }); if (!response.ok) throw new Error(); showLogin(); }
  catch { alert('ログアウトできませんでした。もう一度お試しください。'); }
});
form.addEventListener('submit', event => {
  event.preventDefault(); offset = 0; activeFilters = new URLSearchParams();
  for (const [key, value] of new FormData(form)) if (value !== '') activeFilters.append(key, value);
  search();
});
form.addEventListener('change', () => {
  ++requestId; rows.replaceChildren(); count.textContent = ''; page.textContent = ''; message.textContent = '';
  prev.disabled = true; next.disabled = true; wpBatchItems = [];
});
form.addEventListener('reset', () => { offset = 0; activeFilters = new URLSearchParams(); search(); });
prev.addEventListener('click', () => { offset = Math.max(0, offset - 100); search(); });
next.addEventListener('click', () => { offset += 100; search(); });
// 他の画面スクリプトの読み込み後にセッションを復元する。
document.addEventListener('DOMContentLoaded', () => {
  fetch('/api/session').then(async r => { if (r.status === 401) { showLogin(); return; } if (!r.ok) throw new Error(); showApp(await r.json()); }).catch(() => { showLogin(); loginError.textContent = 'サーバーに接続できませんでした。'; });
});
