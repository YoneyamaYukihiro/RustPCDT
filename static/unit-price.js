// 単価一覧と Excel による全件入れ替え。
const unitPriceSearch = document.querySelector('#unit-price-search');
const unitPriceExport = document.querySelector('#unit-price-export');
const unitPriceFile = document.querySelector('#unit-price-file');
const unitPriceMessage = document.querySelector('#unit-price-message');
const unitPriceRows = document.querySelector('#unit-price-rows');
const unitPriceCount = document.querySelector('#unit-price-count');
let unitPriceHasRows = false, unitPriceBusy = false, unitPriceRequest = 0;

function unitPriceControls() {
  unitPriceSearch.disabled = unitPriceBusy;
  unitPriceExport.disabled = unitPriceBusy || !unitPriceHasRows;
  unitPriceFile.disabled = unitPriceBusy || currentIdentity?.user.save_authority_flag !== 1;
}
function openUnitPrice() {
  ++unitPriceRequest; unitPriceHasRows = false; unitPriceBusy = false;
  unitPriceRows.replaceChildren(); unitPriceCount.textContent = ''; unitPriceMessage.textContent = '';
  unitPriceFile.value = ''; unitPriceControls();
}
async function searchUnitPrices() {
  const request = ++unitPriceRequest;
  unitPriceHasRows = false; unitPriceRows.replaceChildren(); unitPriceCount.textContent = '';
  unitPriceBusy = true; unitPriceControls(); unitPriceMessage.textContent = '読み込み中…';
  try {
    const response = await fetch('/api/unit-prices');
    if (!response.ok) throw new Error(await response.text());
    const rows = await response.json();
    if (request !== unitPriceRequest) return false;
    unitPriceRows.replaceChildren();
    rows.forEach((row, index) => {
      const tr = document.createElement('tr');
      for (const value of [index + 1, row.prts_cd, row.prts_name_j, row.uc, row.update_user_name, row.update_datetime]) {
        const td = document.createElement('td'); td.textContent = value ?? ''; tr.append(td);
      }
      unitPriceRows.append(tr);
    });
    unitPriceHasRows = rows.length > 0; unitPriceCount.textContent = `${rows.length} 件`;
    unitPriceMessage.textContent = rows.length ? '' : '単価データはありません。';
    return true;
  } catch (error) { if (request === unitPriceRequest) { unitPriceHasRows = false; unitPriceMessage.textContent = error.message || '検索に失敗しました。'; } return false; }
  finally { if (request === unitPriceRequest) { unitPriceBusy = false; unitPriceControls(); } }
}
unitPriceSearch.addEventListener('click', searchUnitPrices);
unitPriceExport.addEventListener('click', async () => {
  unitPriceBusy = true; unitPriceControls(); unitPriceMessage.textContent = 'Excel を作成中…';
  try {
    const response = await fetch('/api/unit-prices/excel');
    if (!response.ok) throw new Error(await response.text());
    const url = URL.createObjectURL(await response.blob());
    const link = document.createElement('a'); link.href = url; link.download = 'payment_uc_plus.xlsx'; link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000); unitPriceMessage.textContent = 'Excel を出力しました。';
  } catch (error) { unitPriceMessage.textContent = error.message || 'Excel を出力できませんでした。'; }
  finally { unitPriceBusy = false; unitPriceControls(); }
});
unitPriceFile.addEventListener('change', async () => {
  const file = unitPriceFile.files[0]; if (!file) return;
  unitPriceBusy = true; unitPriceControls(); unitPriceMessage.textContent = 'Excel を確認中…';
  const send = async path => {
    const body = new FormData(); body.append('file', file);
    const response = await fetch(path, { method: 'POST', body });
    if (!response.ok) throw new Error(await response.text());
    return response.json();
  };
  try {
    const preview = await send('/api/unit-prices/preview');
    if (!confirm(`Excel の ${preview.count} 件で、現在の単価データを全件置き換えます。\nこの操作を実行しますか？`)) { unitPriceMessage.textContent = '取込をキャンセルしました。'; return; }
    const result = await send('/api/unit-prices/import');
    const refreshed = await searchUnitPrices();
    if (!refreshed) {
      unitPriceMessage.textContent = `${result.count} 件を取り込みましたが、一覧の再取得に失敗しました。${unitPriceMessage.textContent}`;
    } else {
      unitPriceMessage.textContent = `${result.count} 件を取り込みました。`;
    }
  } catch (error) { unitPriceMessage.textContent = error.message || 'Excel の取込に失敗しました。'; }
  finally { unitPriceFile.value = ''; unitPriceBusy = false; unitPriceControls(); }
});
