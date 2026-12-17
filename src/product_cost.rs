//! 機種コスト集計。移行元のレシピ別計算と工順別平均を再現する。
use super::*;
use axum::body::Body;
use rust_decimal::{prelude::ToPrimitive, Decimal};
use rust_xlsxwriter::{Format, Workbook, Worksheet, XlsxError};

#[derive(Clone, Deserialize)]
pub(super) struct Filter {
    line_id: String,
    sb_id: String,
    category: String,
    design_rule_id: String,
    pd_id: String,
}
#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Choice {
    line_id: String,
    sb_id: String,
    pd_category: String,
    design_rule_id: String,
    pd_id: String,
}
#[derive(sqlx::FromRow)]
struct Traveler {
    step_num: Option<String>,
    op_id: Option<String>,
    step_id: Option<String>,
    wp_id: Option<String>,
    recipe_id: Option<String>,
    wp_name: Option<String>,
    raw: Option<String>,
    interval: Option<String>,
    thickness: Option<String>,
    rf_time: Option<String>,
    lot: Option<String>,
    batch: Option<String>,
}
#[derive(Default, sqlx::FromRow)]
struct Material {
    code: String,
    category: Option<String>,
    uc: Option<String>,
    gas_unit: Option<String>,
    gas_capacity: Option<String>,
    gas_molecular: Option<String>,
    gas_full: Option<String>,
    gas_full_unit: Option<String>,
    gas_remain: Option<String>,
    gas_remain_unit: Option<String>,
    liquid_unit: Option<String>,
    liquid_capacity: Option<String>,
    liquid_capacity_unit: Option<String>,
    gravity: Option<String>,
    dilution: Option<String>,
    target_value: Option<String>,
    object_unit: Option<String>,
    object_value: Option<String>,
    extra: Option<String>,
}
#[derive(sqlx::FromRow)]
struct MaterialUsage {
    wp_id: String,
    recipe_id: String,
    code: String,
    unit: Option<String>,
    value: Option<String>,
}
#[derive(sqlx::FromRow)]
struct PowerUsage {
    wp_id: String,
    recipe_id: String,
    code: Option<String>,
    unit: Option<String>,
    uc_unit: Option<String>,
    uc: Option<String>,
    value: Option<String>,
}
#[derive(sqlx::FromRow)]
struct Maintenance {
    wp_id: String,
    unit: Option<String>,
    accumulate: Option<String>,
    cost: Option<String>,
}
#[derive(sqlx::FromRow)]
struct Property {
    wp_id: String,
    value: Option<String>,
}
#[derive(Clone, Default)]
struct Amounts {
    material: Decimal,
    power: Decimal,
    maintenance: Decimal,
    depreciation: Decimal,
}
impl Amounts {
    fn total(&self) -> Decimal {
        self.material + self.power + self.maintenance + self.depreciation
    }
    fn add(&mut self, other: &Self) {
        self.material += other.material;
        self.power += other.power;
        self.maintenance += other.maintenance;
        self.depreciation += other.depreciation;
    }
    fn divide(&self, n: Decimal) -> Self {
        Self {
            material: self.material / n,
            power: self.power / n,
            maintenance: self.maintenance / n,
            depreciation: self.depreciation / n,
        }
    }
}
#[derive(Serialize, Deserialize)]
pub(super) struct CostRow {
    step_num: String,
    op_id: String,
    step_id: String,
    wp_name: String,
    recipe_id: String,
    material: String,
    power: String,
    maintenance: String,
    depreciation: String,
    total: String,
    step_material: String,
    step_power: String,
    step_maintenance: String,
    step_depreciation: String,
    step_total: String,
}
#[derive(Serialize, Deserialize)]
pub(super) struct Summary {
    pd_id: String,
    pd_version: String,
    material: String,
    power: String,
    maintenance: String,
    depreciation: String,
    total: String,
}
#[derive(Serialize, Deserialize)]
pub(super) struct ResultData {
    summary: Summary,
    rows: Vec<CostRow>,
    #[serde(default)]
    warnings: Vec<String>,
}
#[derive(Deserialize)]
pub(super) struct ExcelInput {
    filter: Filter,
    data: ResultData,
}

fn number(value: &Option<String>) -> Decimal {
    value
        .as_deref()
        .and_then(|v| v.parse().ok())
        .unwrap_or(Decimal::ZERO)
}
fn valid(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 128
}
fn validate(f: &Filter) -> Result<(), ApiError> {
    if [
        &f.line_id,
        &f.sb_id,
        &f.category,
        &f.design_rule_id,
        &f.pd_id,
    ]
    .into_iter()
    .all(|s| valid(s))
    {
        Ok(())
    } else {
        Err((StatusCode::BAD_REQUEST, "検索条件をすべて選択してください"))
    }
}

pub(super) async fn choices(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<Choice>>, ApiError> {
    authorize(&state, &headers, "CostPd", false).await?;
    let rows = sqlx::query_as::<_,Choice>("SELECT DISTINCT line_id,sb_id,pd_category,design_rule_id,pd_id FROM pd WHERE use_flag=1 AND line_id IS NOT NULL AND sb_id IS NOT NULL AND pd_category IS NOT NULL AND design_rule_id IS NOT NULL AND pd_id IS NOT NULL ORDER BY line_id,sb_id,pd_category,design_rule_id,pd_id").fetch_all(&state.pool).await.map_err(db_error)?;
    Ok(Json(rows))
}

// 有効単価とカテゴリ別の使用可能量から使用単位当たりの単価を求める。
fn material_unit(m: &Material) -> Option<(&str, Decimal)> {
    let (unit, quantity) = match m.category.as_deref().unwrap_or("") {
        "GAS" => {
            let unit = m.gas_unit.as_deref()?;
            let full = number(&m.gas_full);
            let remain = number(&m.gas_remain);
            let value = if unit == "kg" {
                full - remain
            } else if unit == "L" {
                let capacity = number(&m.gas_capacity);
                let molecular = number(&m.gas_molecular);
                if capacity == Decimal::ZERO || molecular == Decimal::ZERO {
                    return None;
                }
                let k = Decimal::new(1013, 2);
                let v = Decimal::new(224, 1) * Decimal::from(1000);
                let full_volume = if m.gas_full_unit.as_deref() == Some("Mpa") {
                    capacity * full * k
                } else {
                    full / molecular * v
                };
                let remain_volume = match m.gas_remain_unit.as_deref() {
                    Some("NL") => remain,
                    Some("Mpa") => capacity * remain * k,
                    _ => remain / molecular * v,
                };
                full_volume - remain_volume
            } else {
                return None;
            };
            (unit, value)
        }
        "薬液" | "Photo薬液" | "組立薬液" => {
            let unit = m.liquid_unit.as_deref()?;
            let capacity = number(&m.liquid_capacity);
            let dilution = number(&m.dilution);
            if capacity == Decimal::ZERO {
                return None;
            }
            let quantity = match m.liquid_capacity_unit.as_deref() {
                Some("kg") => {
                    let gravity = number(&m.gravity);
                    if gravity == Decimal::ZERO {
                        return None;
                    }
                    capacity / gravity + dilution
                }
                Some("L" | "cc") => capacity + dilution,
                _ => return None,
            };
            (unit, quantity)
        }
        "Target" => ("kWh", number(&m.target_value)),
        _ => (m.object_unit.as_deref()?, number(&m.object_value)),
    };
    let uc = number(&m.uc);
    if quantity == Decimal::ZERO || uc == Decimal::ZERO {
        return None;
    }
    Some((unit, (uc + number(&m.extra)) / quantity))
}
fn unit_matches(recipe: &str, material: &str) -> bool {
    matches!(
        (recipe, material),
        ("cc/wf", "L")
            | ("g/wf", "kg")
            | ("Wh/wf", "kWh")
            | ("cc/wf", "cc")
            | ("g/wf", "g")
            | ("m/wf", "m")
            | ("pcs/wf", "pcs")
    )
}
fn maintenance_amount(
    unit: Option<&str>,
    price: Decimal,
    thickness: Decimal,
    rf_time: Decimal,
) -> Decimal {
    match unit {
        Some("Wafer毎(wf)") => price,
        Some("kWh毎(kWh)") => rf_time * price,
        Some("膜厚毎(um)") => thickness * price,
        _ => Decimal::ZERO,
    }
}

async fn compute(state: &AppState, f: &Filter) -> Result<ResultData, ApiError> {
    validate(f)?;
    let version: Option<Option<String>> = sqlx::query_scalar("SELECT CAST(pd_version AS CHAR) FROM pd WHERE use_flag=1 AND line_id=? AND sb_id=? AND pd_category=? AND design_rule_id=? AND pd_id=? LIMIT 1").bind(&f.line_id).bind(&f.sb_id).bind(&f.category).bind(&f.design_rule_id).bind(&f.pd_id).fetch_optional(&state.pool).await.map_err(db_error)?;
    let version = version
        .ok_or((StatusCode::NOT_FOUND, "指定された機種が見つかりません"))?
        .unwrap_or_default();
    let travelers=sqlx::query_as::<_,Traveler>("SELECT CAST(a.step_num AS CHAR) AS step_num,a.op_id,a.step_id,a.wp_id,a.recipe_id,b.wp_pj_name AS wp_name,CAST(c.raw_proc_time AS CHAR) AS raw,CAST(c.proc_interval_time AS CHAR) AS `interval`,CAST(c.thickness AS CHAR) AS thickness,CAST(c.rf_time AS CHAR) AS rf_time,CAST(c.lot_size AS CHAR) AS lot,CAST(c.batch_size AS CHAR) AS batch FROM pd_traveler_plus a LEFT JOIN wp b ON a.wp_id=b.wp_id LEFT JOIN recipe c ON c.wp_id=a.wp_id AND c.recipe_id=a.recipe_id AND c.line_id=a.line_id WHERE a.line_id=? AND a.sb_id=? AND a.pd_id=? ORDER BY a.pd_id,a.step_num,a.wp_id").bind(&f.line_id).bind(&f.sb_id).bind(&f.pd_id).fetch_all(&state.pool).await.map_err(db_error)?;
    let materials=sqlx::query_as::<_,Material>("SELECT p.prts_cd AS code,m.material_category AS category,CAST(p.uc AS CHAR) AS uc,g.use_unit AS gas_unit,CAST(g.capacity AS CHAR) AS gas_capacity,CAST(g.molecular AS CHAR) AS gas_molecular,CAST(g.charge_full AS CHAR) AS gas_full,g.charge_full_unit AS gas_full_unit,CAST(g.charge_remain AS CHAR) AS gas_remain,g.charge_remain_unit AS gas_remain_unit,l.use_unit AS liquid_unit,CAST(l.capacity AS CHAR) AS liquid_capacity,l.capacity_unit AS liquid_capacity_unit,CAST(l.specific_gravity AS CHAR) AS gravity,CAST(l.dilution AS CHAR) AS dilution,CAST(t.value AS CHAR) AS target_value,o.use_unit AS object_unit,CAST(o.value AS CHAR) AS object_value,CAST((SELECT SUM(p2.uc*r.value) FROM material_relation r JOIN payment_uc_plus p2 ON p2.prts_cd=r.relation_prts_cd AND p2.invalid_date IS NULL WHERE r.prts_cd=p.prts_cd) AS CHAR) AS extra FROM payment_uc_plus p LEFT JOIN material m ON m.prts_cd=p.prts_cd LEFT JOIN convert_gas_unit g ON g.prts_cd=p.prts_cd LEFT JOIN convert_liquid_unit l ON l.prts_cd=p.prts_cd LEFT JOIN convert_target_unit t ON t.prts_cd=p.prts_cd LEFT JOIN convert_object_unit o ON o.prts_cd=p.prts_cd WHERE p.invalid_date IS NULL AND p.prts_cd IN (SELECT rm.prts_cd FROM recipe_material_usage rm JOIN pd_traveler_plus tr ON tr.wp_id=rm.wp_id AND tr.recipe_id=rm.recipe_id WHERE tr.line_id=? AND tr.sb_id=? AND tr.pd_id=? AND rm.prts_cd IS NOT NULL UNION SELECT pu.prts_cd FROM power_usage_unit pu WHERE pu.line_id=? AND pu.prts_cd IS NOT NULL) ORDER BY p.prts_cd,p.valid_date DESC").bind(&f.line_id).bind(&f.sb_id).bind(&f.pd_id).bind(&f.line_id).fetch_all(&state.pool).await.map_err(db_error)?;
    let mut material_map = HashMap::new();
    for m in &materials {
        material_map.entry(m.code.as_str()).or_insert(m);
    }
    let usages=sqlx::query_as::<_,MaterialUsage>("SELECT DISTINCT a.wp_id,a.recipe_id,b.mu_num,b.prts_cd AS code,c.mu_unit AS unit,CAST(b.value AS CHAR) AS value FROM pd_traveler_plus a JOIN recipe_material_usage b ON a.recipe_id=b.recipe_id AND a.wp_id=b.wp_id LEFT JOIN material c ON b.prts_cd=c.prts_cd WHERE a.line_id=? AND a.sb_id=? AND a.pd_id=? AND b.value>0 AND b.prts_cd IS NOT NULL ORDER BY a.wp_id,a.recipe_id,b.mu_num").bind(&f.line_id).bind(&f.sb_id).bind(&f.pd_id).fetch_all(&state.pool).await.map_err(db_error)?;
    let powers=sqlx::query_as::<_,PowerUsage>("SELECT DISTINCT a.wp_id,a.recipe_id,b.pu_num,c.prts_cd AS code,c.pu_unit AS unit,c.uc_unit,CAST(c.uc AS CHAR) AS uc,CAST(b.value AS CHAR) AS value FROM pd_traveler_plus a JOIN recipe_power_usage b ON a.wp_id=b.wp_id AND a.recipe_id=b.recipe_id JOIN power_usage_unit c ON b.pu_num=c.pu_num AND c.line_id=a.line_id WHERE a.line_id=? AND a.sb_id=? AND a.pd_id=? AND b.value>0 ORDER BY a.wp_id,a.recipe_id,b.pu_num").bind(&f.line_id).bind(&f.sb_id).bind(&f.pd_id).fetch_all(&state.pool).await.map_err(db_error)?;
    let maintenance=sqlx::query_as::<_,Maintenance>("SELECT b.wp_id,b.recipe_accumulate_unit AS unit,CAST(b.recipe_accumulate AS CHAR) AS accumulate,CAST(b.work_cost AS CHAR) AS cost FROM wp a JOIN wp_routine_maintenance b ON b.wp_id=a.wp_id WHERE a.line_id=? AND a.sb_id=? AND b.recipe_accumulate>0 AND b.recipe_accumulate_unit<>'' AND b.work_cost>0 ORDER BY b.wp_id").bind(&f.line_id).bind(&f.sb_id).fetch_all(&state.pool).await.map_err(db_error)?;
    let properties=sqlx::query_as::<_,Property>("SELECT a.wp_id,CAST(a.value_wp AS CHAR) AS value FROM wp_property a JOIN (SELECT MAX(b.year) AS year,b.wp_id FROM wp w JOIN wp_property b ON w.wp_id=b.wp_id WHERE w.line_id=? AND w.sb_id=? GROUP BY b.wp_id) latest ON latest.wp_id=a.wp_id AND latest.year=a.year ORDER BY a.wp_id,a.property_id").bind(&f.line_id).bind(&f.sb_id).fetch_all(&state.pool).await.map_err(db_error)?;
    let mut calculated = Vec::with_capacity(travelers.len());
    let mut steps: HashMap<String, (Amounts, u64, Decimal)> = HashMap::new();
    let mut corrected_rf = false;
    let mut missing_parts = std::collections::BTreeSet::new();
    for t in &travelers {
        let wp = t.wp_id.as_deref().unwrap_or("");
        let recipe = t.recipe_id.as_deref().unwrap_or("");
        let mut cost = Amounts::default();
        for u in usages
            .iter()
            .filter(|u| u.wp_id == wp && u.recipe_id == recipe)
        {
            if let Some((unit, price)) = material_map
                .get(u.code.as_str())
                .and_then(|m| material_unit(m))
                .filter(|(unit, _)| unit_matches(u.unit.as_deref().unwrap_or(""), unit))
            {
                let rate = if matches!(unit, "L" | "kg" | "kWh") {
                    Decimal::from(1000)
                } else {
                    Decimal::ONE
                };
                cost.material += number(&u.value) * price / rate;
            } else {
                missing_parts.insert(u.code.clone());
            }
        }
        let (raw, lot, batch) = (number(&t.raw), number(&t.lot), number(&t.batch));
        if raw > Decimal::ZERO && lot > Decimal::ZERO && batch > Decimal::ZERO {
            for u in powers
                .iter()
                .filter(|u| u.wp_id == wp && u.recipe_id == recipe)
            {
                let conversion = match (u.unit.as_deref(), u.uc_unit.as_deref()) {
                    (Some("L/min"), Some("m3")) => 1000,
                    (Some("kW"), Some("kWh")) => 60,
                    _ => 1,
                };
                let usage = number(&u.value) * raw / Decimal::from(conversion) / lot / batch;
                let price = match u.code.as_deref().filter(|s| !s.trim().is_empty()) {
                    None => number(&u.uc),
                    Some(code) => match material_map.get(code).and_then(|m| material_unit(m)) {
                        Some((_, p)) => p,
                        None => {
                            missing_parts.insert(code.to_owned());
                            Decimal::ZERO
                        }
                    },
                };
                cost.power += usage * price;
            }
        }
        for m in maintenance.iter().filter(|m| m.wp_id == wp) {
            let count = number(&m.accumulate);
            if count > Decimal::ZERO {
                let price = number(&m.cost) / count;
                cost.maintenance += maintenance_amount(
                    m.unit.as_deref(),
                    price,
                    number(&t.thickness),
                    number(&t.rf_time),
                );
                if m.unit.as_deref() == Some("kWh毎(kWh)") {
                    corrected_rf = true;
                }
            }
        }
        let interval = number(&t.interval);
        if interval > Decimal::ZERO && lot > Decimal::ZERO {
            for property in properties.iter().filter(|p| p.wp_id == wp) {
                let value = number(&property.value);
                if value > Decimal::ZERO {
                    cost.depreciation = value / Decimal::from(365 * 24 * 60) * (interval / lot);
                }
            }
        }
        let step = t.step_num.clone().unwrap_or_default();
        let entry = steps.entry(step).or_default();
        entry.0.add(&cost);
        entry.1 += 1;
        entry.2 += cost.total();
        calculated.push(cost);
    }
    let mut sum = Amounts::default();
    let mut total_sum = Decimal::ZERO;
    let mut seen = std::collections::HashSet::new();
    for t in &travelers {
        let step = t.step_num.as_deref().unwrap_or("");
        if seen.insert(step) {
            let (amount, count, total) = &steps[step];
            sum.add(&amount.divide(Decimal::from(*count)));
            total_sum += *total / Decimal::from(*count);
        }
    }
    let rows = travelers
        .into_iter()
        .zip(calculated)
        .map(|(t, cost)| {
            let step = t.step_num.unwrap_or_default();
            let (all, count, total) = &steps[&step];
            let avg = all.divide(Decimal::from(*count));
            CostRow {
                step_num: step,
                op_id: t.op_id.unwrap_or_default(),
                step_id: t.step_id.unwrap_or_default(),
                wp_name: t.wp_name.unwrap_or_default(),
                recipe_id: t.recipe_id.unwrap_or_default(),
                material: cost.material.to_string(),
                power: cost.power.to_string(),
                maintenance: cost.maintenance.to_string(),
                depreciation: cost.depreciation.to_string(),
                total: cost.total().to_string(),
                step_material: avg.material.to_string(),
                step_power: avg.power.to_string(),
                step_maintenance: avg.maintenance.to_string(),
                step_depreciation: avg.depreciation.to_string(),
                step_total: (*total / Decimal::from(*count)).to_string(),
            }
        })
        .collect();
    let mut warnings = Vec::new();
    if !missing_parts.is_empty() {
        warnings.push(format!(
            "単価または単位換算を確認できない部品 {} 件は費用に含まれません。",
            missing_parts.len()
        ));
    }
    if corrected_rf {
        warnings.push("kWh 毎のメンテ費を計算しています。移行元では該当項目が未計算のため、結果が異なる場合があります。".into());
    }
    Ok(ResultData {
        summary: Summary {
            pd_id: f.pd_id.clone(),
            pd_version: version,
            material: sum.material.to_string(),
            power: sum.power.to_string(),
            maintenance: sum.maintenance.to_string(),
            depreciation: sum.depreciation.to_string(),
            total: total_sum.to_string(),
        },
        rows,
        warnings,
    })
}
pub(super) async fn calculate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(f): Query<Filter>,
) -> Result<Json<ResultData>, ApiError> {
    authorize(&state, &headers, "CostPd", false).await?;
    Ok(Json(compute(&state, &f).await?))
}

fn xlsx_error(e: XlsxError) -> ApiError {
    tracing::error!(error=%e,"機種コストの Excel 出力に失敗しました");
    (StatusCode::INTERNAL_SERVER_ERROR, "Excel を出力できません")
}
fn write_text(sheet: &mut Worksheet, row: u32, col: u16, value: &str) -> Result<(), ApiError> {
    sheet.write_string(row, col, value).map_err(xlsx_error)?;
    Ok(())
}
fn write_amount(
    sheet: &mut Worksheet,
    row: u32,
    col: u16,
    value: &str,
    format: &Format,
) -> Result<(), ApiError> {
    let d = value
        .parse::<Decimal>()
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "金額を変換できません"))?;
    if d.normalize().mantissa().unsigned_abs().to_string().len() > 15 {
        sheet.write_string(row, col, value).map_err(xlsx_error)?;
    } else {
        sheet
            .write_number_with_format(
                row,
                col,
                d.to_f64()
                    .ok_or((StatusCode::INTERNAL_SERVER_ERROR, "金額を変換できません"))?,
                format,
            )
            .map_err(xlsx_error)?;
    }
    Ok(())
}
fn workbook(data: &ResultData, f: &Filter) -> Result<Vec<u8>, ApiError> {
    let mut book = Workbook::new();
    let format = Format::new().set_num_format("#,##0.00");
    let sheet = book.add_worksheet();
    sheet.set_name("Summary").map_err(xlsx_error)?;
    write_text(sheet, 0, 0, "機種コスト集計サマリ")?;
    for (i, (label, value)) in [
        ("機種ID", &data.summary.pd_id),
        ("Version", &data.summary.pd_version),
    ]
    .into_iter()
    .enumerate()
    {
        write_text(sheet, (i + 2) as u32, 0, label)?;
        write_text(sheet, (i + 2) as u32, 1, value)?;
    }
    for (i, (label, value)) in [
        ("材料費合計", &data.summary.material),
        ("用力費合計", &data.summary.power),
        ("メンテ費合計", &data.summary.maintenance),
        ("償却費合計", &data.summary.depreciation),
        ("総コスト", &data.summary.total),
    ]
    .into_iter()
    .enumerate()
    {
        write_text(sheet, (i + 4) as u32, 0, label)?;
        write_amount(sheet, (i + 4) as u32, 1, value, &format)?;
    }
    for (i, warning) in data.warnings.iter().enumerate() {
        write_text(sheet, (i + 10) as u32, 0, "注記")?;
        write_text(sheet, (i + 10) as u32, 1, warning)?;
    }
    let sheet = book.add_worksheet();
    sheet.set_name("Detail").map_err(xlsx_error)?;
    let heads = [
        "工場ライン",
        "ライン名",
        "工程ID",
        "工程名",
        "機種ID",
        "工順",
        "大工程",
        "小工程",
        "装置名",
        "レシピID",
        "材料費",
        "用力費",
        "メンテ費",
        "償却費",
        "レシピコスト",
        "小工程材料費",
        "小工程用力費",
        "小工程メンテ費",
        "小工程償却費",
        "小工程合計",
    ];
    for (i, h) in heads.iter().enumerate() {
        write_text(sheet, 0, i as u16, h)?;
    }
    sheet.set_freeze_panes(1, 0).map_err(xlsx_error)?;
    let line_name = match f.line_id.as_str() {
        "H1" => "千歳H1",
        "E2" => "諏訪南E2",
        _ => &f.line_id,
    };
    let sb_name = match f.sb_id.as_str() {
        "1A0" | "B120" => "基板",
        "2A0" | "B220" => "組立",
        "3A0" => "防湿ALD",
        "0A0" => "共通",
        "0B0" => "Facility",
        _ => &f.sb_id,
    };
    for (i, r) in data.rows.iter().enumerate() {
        let n = (i + 1) as u32;
        for (j, v) in [
            &f.line_id,
            line_name,
            &f.sb_id,
            sb_name,
            &f.pd_id,
            &r.step_num,
            &r.op_id,
            &r.step_id,
            &r.wp_name,
            &r.recipe_id,
        ]
        .iter()
        .enumerate()
        {
            write_text(sheet, n, j as u16, v)?;
        }
        for (j, v) in [
            &r.material,
            &r.power,
            &r.maintenance,
            &r.depreciation,
            &r.total,
            &r.step_material,
            &r.step_power,
            &r.step_maintenance,
            &r.step_depreciation,
            &r.step_total,
        ]
        .iter()
        .enumerate()
        {
            write_amount(sheet, n, (j + 10) as u16, v, &format)?;
        }
    }
    let sheet = book.add_worksheet();
    sheet.set_name("StepSummary").map_err(xlsx_error)?;
    for (i, h) in [
        "工順",
        "大工程",
        "小工程",
        "小工程材料費",
        "小工程用力費",
        "小工程メンテ費",
        "小工程償却費",
        "小工程合計",
    ]
    .iter()
    .enumerate()
    {
        write_text(sheet, 0, i as u16, h)?;
    }
    sheet.set_freeze_panes(1, 0).map_err(xlsx_error)?;
    let mut seen = std::collections::HashSet::new();
    let mut n = 1;
    for r in &data.rows {
        if !seen.insert(&r.step_num) {
            continue;
        }
        for (j, v) in [&r.step_num, &r.op_id, &r.step_id].iter().enumerate() {
            write_text(sheet, n, j as u16, v)?;
        }
        for (j, v) in [
            &r.step_material,
            &r.step_power,
            &r.step_maintenance,
            &r.step_depreciation,
            &r.step_total,
        ]
        .iter()
        .enumerate()
        {
            write_amount(sheet, n, (j + 3) as u16, v, &format)?;
        }
        n += 1;
    }
    book.save_to_buffer().map_err(xlsx_error)
}
pub(super) async fn excel(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ExcelInput>,
) -> Result<Response, ApiError> {
    authorize(&state, &headers, "CostPd", false).await?;
    validate(&input.filter)?;
    if input.data.summary.pd_id != input.filter.pd_id || input.data.rows.len() > 100_000 {
        return Err((StatusCode::BAD_REQUEST, "出力対象を確認してください"));
    }
    let bytes = workbook(&input.data, &input.filter)?;
    Response::builder()
        .header(
            header::CONTENT_TYPE,
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        )
        .header(
            header::CONTENT_DISPOSITION,
            "attachment; filename=CostPd.xlsx",
        )
        .body(Body::from(bytes))
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "Excel を出力できません"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn material_units_and_step_averages() {
        let mut sum = Amounts::default();
        sum.add(&Amounts {
            material: Decimal::from(4),
            power: Decimal::from(2),
            ..Default::default()
        });
        sum.add(&Amounts {
            material: Decimal::from(8),
            power: Decimal::from(4),
            ..Default::default()
        });
        let avg = sum.divide(Decimal::from(2));
        assert_eq!(avg.material, Decimal::from(6));
        assert_eq!(avg.total(), Decimal::from(9));
        assert!(unit_matches("cc/wf", "L"));
        assert!(!unit_matches("cc/wf", "kg"));
    }
    #[test]
    fn material_cost_uses_conversion_and_related_cost() {
        let m = Material {
            category: Some("薬液".into()),
            uc: Some("100".into()),
            liquid_unit: Some("L".into()),
            liquid_capacity: Some("8".into()),
            liquid_capacity_unit: Some("kg".into()),
            gravity: Some("2".into()),
            dilution: Some("1".into()),
            extra: Some("25".into()),
            ..Default::default()
        };
        assert_eq!(material_unit(&m), Some(("L", Decimal::from(25))));
        let gas = Material {
            category: Some("GAS".into()),
            uc: Some("200".into()),
            gas_unit: Some("kg".into()),
            gas_full: Some("10".into()),
            gas_remain: Some("2".into()),
            ..Default::default()
        };
        assert_eq!(material_unit(&gas), Some(("kg", Decimal::from(25))));
        let missing = Material {
            category: Some("Target".into()),
            uc: Some("200".into()),
            target_value: Some("0".into()),
            ..Default::default()
        };
        assert!(material_unit(&missing).is_none());
    }
    #[test]
    fn maintenance_units_use_the_corresponding_recipe_measure() {
        let price = Decimal::from(3);
        assert_eq!(
            maintenance_amount(
                Some("Wafer毎(wf)"),
                price,
                Decimal::from(5),
                Decimal::from(7)
            ),
            Decimal::from(3)
        );
        assert_eq!(
            maintenance_amount(
                Some("膜厚毎(um)"),
                price,
                Decimal::from(5),
                Decimal::from(7)
            ),
            Decimal::from(15)
        );
        assert_eq!(
            maintenance_amount(
                Some("kWh毎(kWh)"),
                price,
                Decimal::from(5),
                Decimal::from(7)
            ),
            Decimal::from(21)
        );
    }
    #[tokio::test]
    #[ignore = "開発用 MySQL が必要です"]
    async fn product_cost_and_excel_against_development_db() {
        use calamine::{Reader, Xlsx};
        let _ = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::ERROR)
            .try_init();
        dotenvy::dotenv().ok();
        let pool = MySqlPoolOptions::new()
            .connect(&env::var("DATABASE_URL").unwrap())
            .await
            .unwrap();
        let state = AppState {
            pool,
            sessions: Arc::new(Mutex::new(HashMap::new())),
        };
        let user_id:String=sqlx::query_scalar("SELECT U.user_id FROM user U JOIN role R ON U.role_name=R.roleName JOIN role_menu RM ON RM.roleName=R.roleName JOIN menu M ON M.menu_id=RM.menu_id WHERE LOWER(TRIM(BOTH '/' FROM M.path))='costpd' LIMIT 1").fetch_one(&state.pool).await.expect("機種コスト集計の権限が必要です");
        let response = login(
            State(state.clone()),
            HeaderMap::new(),
            Json(Login { user_id }),
        )
        .await
        .unwrap()
        .into_response();
        let cookie = response
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, HeaderValue::from_str(cookie).unwrap());
        let choices = choices(State(state.clone()), headers.clone())
            .await
            .unwrap()
            .0;
        assert!(!choices.is_empty());
        let sample:Choice=sqlx::query_as("SELECT p.line_id,p.sb_id,p.pd_category,p.design_rule_id,p.pd_id FROM pd p WHERE p.use_flag=1 AND p.pd_category IS NOT NULL AND p.design_rule_id IS NOT NULL AND EXISTS (SELECT 1 FROM pd_traveler_plus t WHERE t.line_id=p.line_id AND t.sb_id=p.sb_id AND t.pd_id=p.pd_id) LIMIT 1").fetch_one(&state.pool).await.unwrap();
        let f = Filter {
            line_id: sample.line_id,
            sb_id: sample.sb_id,
            category: sample.pd_category,
            design_rule_id: sample.design_rule_id,
            pd_id: sample.pd_id,
        };
        assert!(matches!(
            calculate(State(state.clone()), HeaderMap::new(), Query(f.clone())).await,
            Err((StatusCode::UNAUTHORIZED, _))
        ));
        let result = calculate(State(state.clone()), headers.clone(), Query(f.clone()))
            .await
            .unwrap()
            .0;
        assert!(!result.rows.is_empty());
        let count = result.rows.len();
        let mut seen = std::collections::HashSet::new();
        let mut total = Decimal::ZERO;
        for row in &result.rows {
            if seen.insert(&row.step_num) {
                total += row.step_total.parse::<Decimal>().unwrap();
            }
        }
        assert_eq!(total, result.summary.total.parse::<Decimal>().unwrap());
        let response = excel(
            State(state),
            headers,
            Json(ExcelInput {
                filter: f,
                data: result,
            }),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 10 * 1024 * 1024)
            .await
            .unwrap();
        let mut book: Xlsx<_> = Xlsx::new(std::io::Cursor::new(bytes)).unwrap();
        for sheet in ["Summary", "Detail", "StepSummary"] {
            assert!(book.worksheet_range(sheet).is_ok());
        }
        println!("機種コスト集計: {count} 工程・レシピ");
    }
}
