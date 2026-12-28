//! 资源评估页：宏观选址初勘（Open-Meteo ERA5 再分析 + DEM 高程）。
//!
//! 数据来源全部在线：archive-api.open-meteo.com（逐小时时序）与
//! api.open-meteo.com/v1/elevation（5 点高程阵列）。断网时展示错误态；
//! 考核浏览页的离线契约不受影响。
//!
//! 聚合口径对齐 specs/macro-resource-profiler-demo 的 Python 后端：
//! 100m 轮毂风速、kWh/m²/day 总辐射、云量、16 扇区风向玫瑰、
//! 海拔空气密度折损、线性 CF + PR 年发电量粗估（toy 模型）。

use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::Mutex;

use serde::Deserialize;

// ---------------------------------------------------------------------------
// 数据模型
// ---------------------------------------------------------------------------

/// 一次评估的完整结果（口径与 Python demo `/api/profile` 响应一致）。
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub lat: f64,
    pub lon: f64,
    pub start_year: i32,
    pub end_year: i32,
    /// 平均 100m 风速 m/s。
    pub avg_wind_speed: f64,
    /// 平均总辐射 kWh/m²/day。
    pub avg_solar_kwh: f64,
    /// 平均云量 %。
    pub avg_cloud_pct: f64,
    pub elevation_m: f64,
    pub slope_deg: f64,
    /// 修正后空气密度 kg/m³。
    pub air_density: f64,
    /// 风机密度折损系数（修正密度 / 1.225）。
    pub density_derating: f64,
    /// 光伏 PR（含云量惩罚）。
    pub solar_pr: f64,
    /// 风电年发电量 万kWh（默认 50MW）。
    pub wind_annual_10k_kwh: f64,
    /// 光伏年发电量 万kWh（默认 20MW）。
    pub solar_annual_10k_kwh: f64,
    /// 月度平均：12 项，索引 0 = 1 月。
    pub wind_monthly: [f64; 12],
    pub solar_monthly: [f64; 12],
    /// 24h 平均曲线：索引 0 = 0 时。
    pub wind_diurnal: [f64; 24],
    pub solar_diurnal: [f64; 24],
    /// 16 扇区风向玫瑰频率 %，索引 0 = N，顺时针。
    pub wind_rose: [f64; 16],
}

/// 评估任务状态机：UI 侧持有，`Loading` 期间禁止重复请求。
#[derive(Clone, Debug, PartialEq)]
pub enum ProfilerState {
    /// 未选点。
    Idle,
    /// 已选点，正在拉取（含坐标与窗口年份用于展示）。
    Loading { lat: f64, lon: f64 },
    /// 完成（或从缓存命中）。
    Done(Arc<Profile>),
    /// 失败（网络/解析），附人类可读信息。
    Failed { lat: f64, lon: f64, message: String },
}

impl ProfilerState {
    /// 当前选中的坐标（Loading/Done/Failed 都有）。
    pub fn picked(&self) -> Option<(f64, f64)> {
        match self {
            ProfilerState::Idle => None,
            ProfilerState::Loading { lat, lon }
            | ProfilerState::Failed { lat, lon, .. } => Some((*lat, *lon)),
            ProfilerState::Done(p) => Some((p.lat, p.lon)),
        }
    }
}

/// 进程内缓存：坐标取整到 0.001°（与 Python `grid_lat/lon` 一致），
/// 容量 64，超出时淘汰最早插入项。
#[derive(Default)]
pub struct ProfileCache {
    map: HashMap<(u64, u64), Arc<Profile>>,
    order: Vec<(u64, u64)>,
    capacity: usize,
}

impl ProfileCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            map: HashMap::new(),
            order: Vec::new(),
            capacity,
        }
    }

    fn key(lat: f64, lon: f64) -> (u64, u64) {
        // 0.001° 网格量化；乘 1e5 保留一位余量，负值偏移到非负域。
        let q = |v: f64| ((v * 1000.0).round() as i64 + 200_000) as u64;
        (q(lat), q(lon))
    }

    pub fn get(&self, lat: f64, lon: f64) -> Option<Arc<Profile>> {
        self.map.get(&Self::key(lat, lon)).cloned()
    }

    pub fn insert(&mut self, profile: Profile) {
        let key = Self::key(profile.lat, profile.lon);
        if !self.map.contains_key(&key) {
            self.order.push(key);
            if self.order.len() > self.capacity {
                let evict = self.order.remove(0);
                self.map.remove(&evict);
            }
        }
        self.map.insert(key, Arc::new(profile));
    }
}

/// 跨线程共享缓存：后台线程写入，UI 线程读取。
pub type SharedCache = Arc<Mutex<ProfileCache>>;

// ---------------------------------------------------------------------------
// Open-Meteo 响应模型（仅解析用到的字段）
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct ArchiveResponse {
    hourly: Hourly,
}

#[derive(Deserialize)]
struct Hourly {
    time: Vec<String>,
    #[serde(rename = "wind_speed_100m")]
    wind_speed: Vec<Option<f64>>,
    #[serde(rename = "wind_direction_100m")]
    wind_dir: Vec<Option<f64>>,
    #[serde(rename = "shortwave_radiation")]
    shortwave: Vec<Option<f64>>,
    #[serde(rename = "cloud_cover")]
    cloud: Vec<Option<f64>>,
}

#[derive(Deserialize)]
struct ElevationResponse {
    elevation: Vec<f64>,
}

// ---------------------------------------------------------------------------
// 聚合计算（纯函数，可测试）
// ---------------------------------------------------------------------------

/// 月度标签，与 Python `months_mapped` 一致。
pub const MONTHS: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];

/// 聚合输入行：从 archive 响应抽取的有效小时记录。
#[derive(Clone, Copy, Debug)]
pub(crate) struct HourRow {
    hour: u32,
    month: u32,
    wind: f64,
    dir: f64,
    solar: f64,
    cloud: f64,
}

/// 聚合逐小时时序（口径：均值、月均、日曲线、16 扇区玫瑰）。
/// `wind_speed`/`solar`/`cloud` 缺失（None）的行整行跳过，与 Python 一致。
pub fn aggregate_meteorology(rows: &[HourRow]) -> MeteoAggregate {
    let mut wind_hourly = [0f64; 24];
    let mut solar_hourly = [0f64; 24];
    let mut counts_hourly = [0u64; 24];
    let mut wind_monthly = [0f64; 12];
    let mut solar_monthly = [0f64; 12];
    let mut counts_monthly = [0u64; 12];
    let mut rose = [0u64; 16];
    let mut sum_wind = 0f64;
    let mut sum_solar = 0f64;
    let mut sum_cloud = 0f64;
    let mut count = 0u64;

    for r in rows {
        wind_hourly[r.hour as usize] += r.wind;
        solar_hourly[r.hour as usize] += r.solar;
        counts_hourly[r.hour as usize] += 1;
        let m = (r.month - 1) as usize;
        wind_monthly[m] += r.wind;
        solar_monthly[m] += r.solar;
        counts_monthly[m] += 1;
        // 22.5°/扇区，与 Python `int((wd + 11.25) / 22.5) % 16` 一致。
        let sector = ((r.dir + 11.25) / 22.5) as usize % 16;
        rose[sector] += 1;
        sum_wind += r.wind;
        sum_solar += r.solar;
        sum_cloud += r.cloud;
        count += 1;
    }

    let avg = |s: f64, n: u64| if n > 0 { s / n as f64 } else { 0.0 };
    let mut wind_diurnal = [0f64; 24];
    let mut solar_diurnal = [0f64; 24];
    for i in 0..24 {
        wind_diurnal[i] = round2(avg(wind_hourly[i], counts_hourly[i] as u64));
        solar_diurnal[i] = round2(avg(solar_hourly[i], counts_hourly[i] as u64));
    }
    let mut wind_rose_pct = [0f64; 16];
    for i in 0..16 {
        wind_rose_pct[i] = round2(rose[i] as f64 / count.max(1) as f64 * 100.0);
    }
    let mut wind_monthly_avg = [0f64; 12];
    let mut solar_monthly_kwh = [0f64; 12];
    for i in 0..12 {
        let m_wind = avg(wind_monthly[i], counts_monthly[i] as u64);
        let m_solar_w = avg(solar_monthly[i], counts_monthly[i] as u64);
        wind_monthly_avg[i] = round2(m_wind);
        // W/m² → kWh/m²/day：×24/1000。
        solar_monthly_kwh[i] = round2(m_solar_w * 24.0 / 1000.0);
    }

    MeteoAggregate {
        avg_wind: round2(avg(sum_wind, count)),
        avg_solar_kwh: round2(avg(sum_solar, count) * 24.0 / 1000.0),
        avg_cloud: round2(avg(sum_cloud, count)),
        wind_monthly: wind_monthly_avg,
        solar_monthly: solar_monthly_kwh,
        wind_diurnal,
        solar_diurnal,
        wind_rose: wind_rose_pct,
    }
}

/// 聚合结果（不含坐标/年份等元数据）。
#[derive(Clone, Debug, PartialEq)]
pub struct MeteoAggregate {
    pub avg_wind: f64,
    pub avg_solar_kwh: f64,
    pub avg_cloud: f64,
    pub wind_monthly: [f64; 12],
    pub solar_monthly: [f64; 12],
    pub wind_diurnal: [f64; 24],
    pub solar_diurnal: [f64; 24],
    pub wind_rose: [f64; 16],
}

/// 5 点高程阵列 → 中心海拔 + 坡度（度）。
/// `delta = 0.001°`（~111m）；南北梯度除以 `2·delta·111320`，
/// 东西再乘 `cos(lat)`，坡度 = atan(梯度模长)。
pub fn terrain_from_elevations(elevations: &[f64], lat: f64) -> (f64, f64) {
    if elevations.len() < 5 {
        return (0.0, 0.0);
    }
    let (z_c, z_n, z_s, z_e, z_w) = (elevations[0], elevations[1], elevations[2], elevations[3], elevations[4]);
    let delta = 0.001f64;
    let dy = 2.0 * delta * 111320.0;
    let dx = 2.0 * delta * 111320.0 * lat.to_radians().cos();
    let dz_dy = (z_n - z_s) / dy;
    let dz_dx = (z_e - z_w) / dx;
    let slope = dz_dx.hypot(dz_dy).atan().to_degrees();
    (z_c, (slope * 100.0).round() / 100.0)
}

/// 产能粗估（toy 模型，口径对齐 Python demo）。
/// 风电：线性 CF = clamp((v-3)/10, 0, 0.5) × 密度折损；
/// 光伏：PR = 0.82 - 云量惩罚(0/2/4%)。
pub fn estimate_yield(
    avg_wind: f64,
    avg_solar_kwh: f64,
    avg_cloud: f64,
    elevation: f64,
    wind_mw: f64,
    solar_mw: f64,
) -> (f64, f64, f64, f64) {
    let air_density = 1.225f64 * (-0.0001184 * elevation).exp();
    let density_derating = air_density / 1.225;
    let wind_cf = ((avg_wind - 3.0) / 10.0).clamp(0.0, 0.5) * density_derating;
    let wind_annual_mwh = wind_mw * 8760.0 * wind_cf;

    let cloud_penalty = if avg_cloud > 55.0 {
        0.04
    } else if avg_cloud > 40.0 {
        0.02
    } else {
        0.0
    };
    let solar_pr = 0.82 - cloud_penalty;
    let solar_annual_mwh = solar_mw * avg_solar_kwh * 365.0 * solar_pr;

    (
        air_density,
        density_derating,
        (wind_annual_mwh / 10.0 * 100.0).round() / 100.0,
        (solar_annual_mwh / 10.0 * 100.0).round() / 100.0,
    )
}

/// 组装最终 Profile（纯函数，便于测试）。
pub fn assemble_profile(
    lat: f64,
    lon: f64,
    start_year: i32,
    end_year: i32,
    met: MeteoAggregate,
    elevation: f64,
    slope: f64,
    wind_mw: f64,
    solar_mw: f64,
) -> Profile {
    let (air_density, density_derating, wind_y, solar_y) =
        estimate_yield(met.avg_wind, met.avg_solar_kwh, met.avg_cloud, elevation, wind_mw, solar_mw);
    Profile {
        lat,
        lon,
        start_year,
        end_year,
        avg_wind_speed: met.avg_wind,
        avg_solar_kwh: met.avg_solar_kwh,
        avg_cloud_pct: met.avg_cloud,
        elevation_m: (elevation * 10.0).round() / 10.0,
        slope_deg: slope,
        air_density: (air_density * 1000.0).round() / 1000.0,
        density_derating,
        solar_pr: met_solar_pr_rounded(met.avg_cloud),
        wind_annual_10k_kwh: wind_y,
        solar_annual_10k_kwh: solar_y,
        wind_monthly: met.wind_monthly,
        solar_monthly: met.solar_monthly,
        wind_diurnal: met.wind_diurnal,
        solar_diurnal: met.solar_diurnal,
        wind_rose: met.wind_rose,
    }
}

fn met_solar_pr_rounded(avg_cloud: f64) -> f64 {
    let penalty = if avg_cloud > 55.0 {
        0.04
    } else if avg_cloud > 40.0 {
        0.02
    } else {
        0.0
    };
    ((0.82 - penalty) * 1000.0f64).round() / 10.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

// ---------------------------------------------------------------------------
// 网络请求（阻塞调用，必须在后台线程执行）
// ---------------------------------------------------------------------------

const UAGENT: &str = "WSPViewer";

/// 拉取 archive 逐小时时序并聚合。失败返回 Err（网络或解析）。
pub fn fetch_meteorology(
    lat: f64,
    lon: f64,
    start_year: i32,
    end_year: i32,
) -> Result<MeteoAggregate, String> {
    let url = format!(
        "https://archive-api.open-meteo.com/v1/archive?latitude={:.3}&longitude={:.3}\
&start_date={start_year}-01-01&end_date={end_year}-12-31\
&hourly=wind_speed_100m,wind_direction_100m,shortwave_radiation,cloud_cover&timezone=auto",
        lat, lon
    );
    let resp: ArchiveResponse = ureq::get(&url)
        .timeout(std::time::Duration::from_secs(30))
        .set("User-Agent", UAGENT)
        .call()
        .map_err(|e| format!("ERA5 请求失败: {e}"))?
        .into_json()
        .map_err(|e| format!("ERA5 响应解析失败: {e}"))?;

    let n = resp.hourly.time.len();
    let mut rows = Vec::with_capacity(n);
    for i in 0..n {
        let t = &resp.hourly.time[i];
        // ISO "YYYY-MM-DDTHH:MM"
        if t.len() < 13 {
            continue;
        }
        let (Some(w), Some(d), Some(s), Some(c)) = (
            resp.hourly.wind_speed.get(i).copied().flatten(),
            resp.hourly.wind_dir.get(i).copied().flatten(),
            resp.hourly.shortwave.get(i).copied().flatten(),
            resp.hourly.cloud.get(i).copied().flatten(),
        ) else {
            continue;
        };
        rows.push(HourRow {
            hour: t[11..13].parse().unwrap_or(0),
            month: t[5..7].parse().unwrap_or(1),
            wind: w,
            dir: d,
            solar: s,
            cloud: c,
        });
    }
    if rows.is_empty() {
        return Err("该坐标无有效 ERA5 数据（可能超出覆盖范围）".into());
    }
    Ok(aggregate_meteorology(&rows))
}

/// 拉取 5 点高程（中心/北/南/东/西，delta 0.001°）。
pub fn fetch_terrain(lat: f64, lon: f64) -> Result<(f64, f64), String> {
    let delta = 0.001f64;
    let lats = [lat, lat + delta, lat - delta, lat, lat];
    let lons = [lon, lon, lon, lon + delta, lon - delta];
    let lat_q: Vec<String> = lats.iter().map(|v| format!("{v:.6}")).collect();
    let lon_q: Vec<String> = lons.iter().map(|v| format!("{v:.6}")).collect();
    let url = format!(
        "https://api.open-meteo.com/v1/elevation?latitude={}&longitude={}",
        lat_q.join(","),
        lon_q.join(",")
    );
    let resp: ElevationResponse = ureq::get(&url)
        .timeout(std::time::Duration::from_secs(10))
        .set("User-Agent", UAGENT)
        .call()
        .map_err(|e| format!("高程请求失败: {e}"))?
        .into_json()
        .map_err(|e| format!("高程响应解析失败: {e}"))?;
    Ok(terrain_from_elevations(&resp.elevation, lat))
}

/// 拉取窗口年份上限（防误用拉爆 API）。
pub fn clamp_window(start_year: i32, end_year: i32) -> (i32, i32) {
    let (s, e) = if end_year - start_year > 5 {
        (end_year - 5, end_year)
    } else {
        (start_year, end_year)
    };
    (s.max(1940), e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(h: u32, m: u32, w: f64, d: f64, s: f64, c: f64) -> HourRow {
        HourRow { hour: h, month: m, wind: w, dir: d, solar: s, cloud: c }
    }

    #[test]
    fn aggregate_means_match_hand_computed() {
        // 2 行同小时同月：均值 = (10+20)/2；玫瑰两个不同扇区各 50%。
        let rows = vec![row(0, 1, 10.0, 0.0, 100.0, 30.0), row(0, 1, 20.0, 180.0, 200.0, 50.0)];
        let m = aggregate_meteorology(&rows);
        assert_eq!(m.avg_wind, 15.0);
        assert_eq!(m.avg_solar_kwh, (150.0f64 * 24.0 / 1000.0 * 100.0).round() / 100.0);
        assert_eq!(m.avg_cloud, 40.0);
        assert_eq!(m.wind_monthly[0], 15.0);
        assert!((m.wind_rose[0] - 50.0).abs() < 0.01); // dir 0 → N 扇区
        assert!((m.wind_rose[8] - 50.0).abs() < 0.01); // dir 180 → S 扇区
        assert_eq!(m.wind_diurnal[0], 15.0);
    }

    #[test]
    fn rose_sector_boundaries_match_python() {
        // Python: int((wd + 11.25) / 22.5) % 16
        // dir 11.24 → 0(N)，11.25 → 1(NNE)，349 → 0(NNW 归并 N 扇区，Python 同款取整)
        let rows = vec![row(0, 1, 5.0, 11.24, 100.0, 0.0)];
        assert_eq!(aggregate_meteorology(&rows).wind_rose[0], 100.0);
        let rows = vec![row(0, 1, 5.0, 11.25, 100.0, 0.0)];
        assert_eq!(aggregate_meteorology(&rows).wind_rose[1], 100.0);
        let rows = vec![row(0, 1, 5.0, 349.0, 100.0, 0.0)];
        assert_eq!(aggregate_meteorology(&rows).wind_rose[0], 100.0);
    }

    #[test]
    fn terrain_slope_matches_hand_computed() {
        // 南北差 20m over 222.64m = atan(20/222.64) ≈ 5.133°；东西 0。
        let e = [100.0, 110.0, 90.0, 100.0, 100.0];
        let (ele, slope) = terrain_from_elevations(&e, 37.0);
        assert_eq!(ele, 100.0);
        assert!((slope - 5.13).abs() < 0.02, "slope {slope}");
    }

    #[test]
    fn terrain_short_input_returns_zero() {
        assert_eq!(terrain_from_elevations(&[1.0, 2.0], 37.0), (0.0, 0.0));
    }

    #[test]
    fn yield_matches_python_formula() {
        // Python: v=8, cloud=30, elev=0 → cf=(8-3)/10=0.5 clamp 0.5, pr=0.82
        let (ad, dr, wy, sy) = estimate_yield(8.0, 4.5, 30.0, 0.0, 50.0, 20.0);
        assert_eq!(ad, 1.225);
        assert_eq!(dr, 1.0);
        // wind: 50MW × 8760h × 0.5 = 219000 MWh → /10 = 21900 万kWh
        assert!((wy - 21900.0).abs() < 0.01);
        // solar: 20MW × 4.5kWh × 365 × 0.82 = 26937 MWh → /10 = 2693.7 万kWh
        assert!((sy - 2693.7).abs() < 0.01);
    }

    #[test]
    fn cloud_penalty_tiers_match_python() {
        let (.., sy1) = estimate_yield(8.0, 4.5, 41.0, 0.0, 50.0, 20.0);
        let (.., sy2) = estimate_yield(8.0, 4.5, 56.0, 0.0, 50.0, 20.0);
        // 41% → 0.02 惩罚；56% → 0.04
        assert!((sy1 - 20.0 * 4.5 * 365.0 * 0.80 / 10.0).abs() < 0.01);
        assert!((sy2 - 20.0 * 4.5 * 365.0 * 0.78 / 10.0).abs() < 0.01);
    }

    #[test]
    fn clamp_window_enforces_five_years() {
        assert_eq!(clamp_window(2020, 2026), (2021, 2026));
        assert_eq!(clamp_window(2023, 2025), (2023, 2025));
        assert_eq!(clamp_window(1900, 2000), (1995, 2000));
    }


    #[test]
    fn cache_grid_quantization() {
        let mut c = ProfileCache::new(8);
        let mk = |lat: f64| assemble_profile(lat, 122.0, 2023, 2025, MeteoAggregate {
            avg_wind: 6.0, avg_solar_kwh: 4.0, avg_cloud: 40.0,
            wind_monthly: [0.0; 12], solar_monthly: [0.0; 12],
            wind_diurnal: [0.0; 24], solar_diurnal: [0.0; 24], wind_rose: [0.0; 16],
        }, 100.0, 2.0, 50.0, 20.0);
        c.insert(mk(37.0001));
        // 0.0001 < 0.001 网格 → 同一键命中
        assert!(c.get(37.0004, 122.0).is_some());
    }

    #[test]
    fn golden_parity_with_python_reference() {
        // Python demo 同坐标（37.0,122.0, 2023–2025）聚合的黄金参照：
        // 快照 viewer/tests/era5-golden.json（26304 行逐小时）。
        let raw = include_str!("../tests/era5-golden.json");
        let v: serde_json::Value = serde_json::from_str(raw).unwrap();
        let h = &v["hourly"];
        let times = h["time"].as_array().unwrap();
        let wind = h["wind_speed_100m"].as_array().unwrap();
        let dirs = h["wind_direction_100m"].as_array().unwrap();
        let sw = h["shortwave_radiation"].as_array().unwrap();
        let cloud = h["cloud_cover"].as_array().unwrap();
        let mut rows = Vec::new();
        for i in 0..times.len() {
            let t = times[i].as_str().unwrap();
            let (Some(w), Some(d), Some(s), Some(c)) = (
                wind[i].as_f64(),
                dirs[i].as_f64(),
                sw[i].as_f64(),
                cloud[i].as_f64(),
            ) else {
                continue;
            };
            rows.push(HourRow {
                hour: t[11..13].parse().unwrap(),
                month: t[5..7].parse().unwrap(),
                wind: w,
                dir: d,
                solar: s,
                cloud: c,
            });
        }
        assert_eq!(rows.len(), 26304);
        let m = aggregate_meteorology(&rows);
        assert!((m.avg_wind - 21.39).abs() < 0.01, "wind {}", m.avg_wind);
        assert!((m.avg_solar_kwh - 4.2).abs() < 0.01, "solar {}", m.avg_solar_kwh);
        assert!((m.avg_cloud - 51.28).abs() < 0.01, "cloud {}", m.avg_cloud);
        assert!((m.wind_rose[0] - 14.06).abs() < 0.01, "rose N {}", m.wind_rose[0]);
        assert!((m.wind_rose[9] - 14.44).abs() < 0.01, "rose max {}", m.wind_rose[9]);
        let expect_wm = [22.25, 23.48, 24.12, 23.61, 22.67, 19.3, 20.86, 17.77, 16.6, 20.45, 22.05, 23.56];
        let expect_s = [2.49, 3.41, 4.66, 5.35, 5.65, 5.88, 5.38, 5.13, 4.26, 3.37, 2.55, 2.22];
        for i in 0..12 {
            assert!(
                (m.wind_monthly[i] - expect_wm[i]).abs() < 0.01,
                "wind m{i}: {} vs {}", m.wind_monthly[i], expect_wm[i]
            );
            assert!(
                (m.solar_monthly[i] - expect_s[i]).abs() < 0.01,
                "solar m{i}: {} vs {}", m.solar_monthly[i], expect_s[i]
            );
        }
    }
}
