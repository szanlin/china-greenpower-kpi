//! 只读数据访问层（rusqlite，同步）。

use anyhow::{Context, Result};
use rusqlite::Connection;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct Region {
    pub id: String,
    pub name: String,
    pub energy: String,
    pub sort_order: i64,
    /// 该区域适用的省份清单（`region.applicability`，顿号分隔，如“上海市、江苏省”）。
    pub applicability: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Scene {
    pub key: String,
    pub label: String,
}

#[derive(Debug, Clone)]
pub struct Metric {
    pub id: i64,
    pub idx: i64,
    pub title: String,
    pub range_html: Option<String>,
    pub resolution: Option<String>,
    pub report: Option<String>,
    pub value_html: Option<String>,
    pub method_html: Option<String>,
    pub exempt_html: Option<String>,
}

/// 指标关联的原文出处（文档名 + 页码，页码为 0 基，展示时 +1）。
#[derive(Debug, Clone)]
pub struct MetricSource {
    pub doc_id: String,
    pub doc_name: String,
    pub page: i64,
}

/// 区域对应的官方文件链接。
#[derive(Debug, Clone)]
pub struct SourceLink {
    pub url: String,
    pub label: String,
}

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub metric_id: i64,
    pub region_id: String,
    pub scene_key: String,
    pub region_name: String,
    pub scene_label: String,
    pub title: String,
}

pub struct Store {
    db: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .with_context(|| format!("打开 {}", path.display()))?;
        Ok(Self { db })
    }

    pub fn regions(&self) -> Result<Vec<Region>> {
        let mut st = self.db.prepare(
            "SELECT id, name, energy, sort_order, applicability FROM region ORDER BY sort_order",
        )?;
        let rows = st
            .query_map([], |r| {
                Ok(Region {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    energy: r.get(2)?,
                    sort_order: r.get(3)?,
                    applicability: r.get(4)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn scenes(&self, region_id: &str) -> Result<Vec<Scene>> {
        let mut st = self
            .db
            .prepare("SELECT key, label FROM scene WHERE region_id=?1 ORDER BY sort_order")?;
        let rows = st
            .query_map([region_id], |r| {
                Ok(Scene {
                    key: r.get(0)?,
                    label: r.get(1)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn metrics(&self, region_id: &str, scene_key: &str) -> Result<Vec<Metric>> {
        let mut st = self.db.prepare(
            "SELECT id, idx, title, range_html, resolution, report,
                    value_html, method_html, exempt_html
             FROM metric WHERE region_id=?1 AND scene_key=?2 ORDER BY idx",
        )?;
        let rows = st
            .query_map([region_id, scene_key], |r| {
                Ok(Metric {
                    id: r.get(0)?,
                    idx: r.get(1)?,
                    title: r.get(2)?,
                    range_html: r.get(3)?,
                    resolution: r.get(4)?,
                    report: r.get(5)?,
                    value_html: r.get(6)?,
                    method_html: r.get(7)?,
                    exempt_html: r.get(8)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// 指标引用的原文页（按 seq 排序）。
    pub fn metric_sources(&self, metric_id: i64) -> Result<Vec<MetricSource>> {
        let mut st = self.db.prepare(
            "SELECT mp.doc_id, COALESCE(d.name,''), mp.page
             FROM metric_page mp LEFT JOIN doc d ON d.id = mp.doc_id
             WHERE mp.metric_id=?1 ORDER BY mp.seq",
        )?;
        let rows = st
            .query_map([metric_id], |r| {
                Ok(MetricSource {
                    doc_id: r.get(0)?,
                    doc_name: r.get(1)?,
                    page: r.get(2)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// 区域对应的官方文件链接。
    ///
    /// `source_link.region_name` 目前全为空，提取器只填了 `sort_order`；
    /// 这里用固定的区域序号映射兜底，待提取器回填 `region_name` 后可改为按名查询。
    pub fn source_links(&self, region_sort_order: i64) -> Result<Vec<SourceLink>> {
        let slots = match source_link_slot(region_sort_order) {
            Some(v) => v,
            None => return Ok(vec![]),
        };
        let mut st = self
            .db
            .prepare("SELECT sort_order, url, COALESCE(label,'') FROM source_link ORDER BY sort_order")?;
        let mut rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    SourceLink {
                        url: r.get(1)?,
                        label: r.get(2)?,
                    },
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.retain(|(order, _)| slots.contains(order));
        Ok(rows.into_iter().map(|(_, link)| link).collect())
    }

    /// FTS5 搜索。metric_fts 是 contentless 表（content=''），列值不可回读，
    /// 因此 MATCH 命中后 JOIN metric 取展示字段。
    pub fn search(&self, query: &str) -> Result<Vec<SearchHit>> {
        let q: String = query
            .split_whitespace()
            .map(|w| format!("\"{}\"*", w.replace('"', "")))
            .collect::<Vec<_>>()
            .join(" ");
        if q.is_empty() {
            return Ok(vec![]);
        }
        let mut st = self.db.prepare(
            "SELECT f.rowid, m.region_id, m.scene_key, g.name, s.label, m.title
             FROM metric_fts f
             JOIN metric m ON m.id = f.rowid
             JOIN region g ON g.id = m.region_id
             JOIN scene s ON s.region_id = m.region_id AND s.key = m.scene_key
             WHERE metric_fts MATCH ?1
             ORDER BY rank
             LIMIT 100",
        )?;
        let rows = st
            .query_map([&q], |r| {
                Ok(SearchHit {
                    metric_id: r.get(0)?,
                    region_id: r.get(1)?,
                    scene_key: r.get(2)?,
                    region_name: r.get(3)?,
                    scene_label: r.get(4)?,
                    title: r.get(5)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

/// 区域 `sort_order` → `source_link.sort_order` 列表。
///
/// 光伏 0..13、风电 14..27 共用同一套区域内顺序；山西（8）与西北（11）
/// 各有两个官方文件（主文件 + 补充规则）。
pub fn source_link_slot(region_sort_order: i64) -> Option<&'static [i64]> {
    let idx = match region_sort_order {
        0..=13 => region_sort_order,
        14..=27 => region_sort_order - 14,
        _ => return None,
    };
    const MAP: [&[i64]; 14] = [
        &[0],
        &[1],
        &[2],
        &[3],
        &[4],
        &[5],
        &[6],
        &[7],
        &[8, 9],
        &[10],
        &[11],
        &[12, 13],
        &[14],
        &[15],
    ];
    MAP.get(idx as usize).copied()
}
