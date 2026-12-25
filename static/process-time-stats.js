// 小工程別の作業時間・待ち時間を集計する。
const processStatsForm = document.querySelector('#process-time-stats-form');
const processStatsRows = document.querySelector('#process-time-stats-rows');
const processStatsMessage = document.querySelector('#process-time-stats-message');
const processStatsCount = document.querySelector('#process-time-stats-count');
let processStatsChoices = [], processStatsRequest = 0;
const processStatsKeys = ['line_id', 'sb_id', 'pd_id'];
function clearProcessStats() {
  ++processStatsRequest;
  processStatsRows.replaceChildren();
  processStatsCount.textContent = '';
  processStatsMessage.textContent = '';
}
function processStatsOptions(index) {
  const key = processStatsKeys[index];
  const choices = processStatsChoices.filter(c => processStatsKeys.slice(0, index).every(k => c[k] === processStatsForm.elements[k].value));
  options(processStatsForm.elements[key], choices.map(c => c[key]), '選択してください', key === 'line_id' ? lineNames : key === 'sb_id' ? processNames : null);
}
async function openProcessTimeStats() {
  clearProcessStats(); processStatsForm.reset(); processStatsChoices = [];
  for (const key of processStatsKeys) options(processStatsForm.elements[key], [], '選択してください');
  const end = new Date(); end.setDate(end.getDate() - 1);
  const start = new Date(end); start.setFullYear(start.getFullYear() - 1);
  const localDate = d => [d.getFullYear(), String(d.getMonth() + 1).padStart(2, '0'), String(d.getDate()).padStart(2, '0')].join('-');
  processStatsForm.elements.start_date.value = localDate(start);
  processStatsForm.elements.end_date.value = localDate(end);
  const request = processStatsRequest;
  try {
    const response = await fetch('/api/production/choices?page=ProcessTimeStats');
    if (!response.ok) throw new Error(await response.text());
    const choices = await response.json();
    if (request !== processStatsRequest) return;
    processStatsChoices = choices; processStatsOptions(0);
  } catch (error) { if (request === processStatsRequest) processStatsMessage.textContent = error.message || '検索条件を取得できませんでした。'; }
}
processStatsKeys.forEach((key, index) => processStatsForm.elements[key].addEventListener('change', () => {
  clearProcessStats();
  for (const next of processStatsKeys.slice(index + 1)) options(processStatsForm.elements[next], [], '選択してください');
  if (index < 2 && processStatsForm.elements[key].value) processStatsOptions(index + 1);
}));
for (const key of ['start_date', 'end_date']) processStatsForm.elements[key].addEventListener('change', clearProcessStats);
function processStatsNumber(value) {
  if (value == null) return '—';
  const n = Number(value);
  return Number.isFinite(n) ? n.toLocaleString('ja-JP', {minimumFractionDigits: 3, maximumFractionDigits: 3}) : '—';
}
processStatsForm.addEventListener('submit', async event => {
  event.preventDefault(); clearProcessStats();
  const request = processStatsRequest, filter = Object.fromEntries(new FormData(processStatsForm));
  if (filter.start_date > filter.end_date) { processStatsMessage.textContent = '開始日は終了日以前を指定してください。'; return; }
  processStatsMessage.textContent = '検索中…';
  try {
    const response = await fetch('/api/process-time-stats?' + new URLSearchParams(filter));
    if (!response.ok) throw new Error(await response.text());
    const rows = await response.json();
    if (request !== processStatsRequest) return;
    const numeric = ['work_mean', 'work_median', 'wait_mean', 'wait_median'];
    for (const row of rows) {
      const tr = document.createElement('tr');
      for (const key of ['step_num', 'op_id', 'step_id', 'work_mean', 'work_median', 'work_count', 'wait_mean', 'wait_median', 'wait_count']) cell(tr, numeric.includes(key) ? processStatsNumber(row[key]) : row[key]);
      processStatsRows.append(tr);
    }
    processStatsCount.textContent = `${rows.length} 件`;
    processStatsMessage.textContent = rows.length ? '' : '該当する工程データはありません。';
  } catch (error) { if (request === processStatsRequest) processStatsMessage.textContent = error.message || '検索できませんでした。'; }
});
