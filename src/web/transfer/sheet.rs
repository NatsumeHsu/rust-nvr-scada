//! CSV text and the columns of every settings table.
//!
//! One file can hold several tables. Each starts with a row such as `#tags`,
//! followed by its header. Spreadsheets may pad these rows with empty cells.
use serde_json::{Map, Value};

pub(super) type Row = Map<String, Value>;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Type {
    Int,
    Num,
    Bool,
    Text,
    /// A list, written as JSON.
    List,
    /// A number, true, false or text.
    Any,
    /// Only for the reader. Importing ignores it.
    Note,
}
use Type::*;

pub(super) type Column = (&'static str, &'static str, Type);

pub(super) struct Section {
    pub name: &'static str,
    pub title: &'static str,
    /// The leading columns that identify an entry.
    pub keys: usize,
    /// Whether an entry takes several rows, which are then replaced together.
    pub many: bool,
    pub columns: &'static [Column],
}

/// In the order in which they depend on each other.
pub(super) const SECTIONS: [Section; 16] = [
    Section {
        name: "general",
        title: "保存與一般設定",
        keys: 1,
        many: false,
        columns: &[
            ("name", "設定", Text),
            ("value", "值", Int),
            ("note", "說明", Note),
        ],
    },
    Section {
        name: "cameras",
        title: "攝影機",
        keys: 1,
        many: false,
        columns: &[
            ("id", "ID", Text),
            ("name", "名稱", Text),
            ("rtsp", "RTSP 網址", Text),
            ("segment_seconds", "分段秒數", Int),
            ("udp", "使用 UDP", Bool),
            ("h265", "H.265", Bool),
        ],
    },
    Section {
        name: "plcs",
        title: "PLC",
        keys: 1,
        many: false,
        columns: &[
            ("id", "ID", Text),
            ("name", "名稱", Text),
            ("unit", "站號", Int),
            ("tcp", "IP 與連接埠", Text),
            ("serial", "串列埠", Text),
            ("baud", "鮑率", Int),
            ("parity", "同位元檢查", Text),
            ("stop_bits", "停止位元", Int),
            ("period_ms", "更新週期 ms", Int),
            ("timeout_ms", "逾時 ms", Int),
            ("max_gap", "最大位址間隔", Int),
            ("max_registers", "單次暫存器上限", Int),
            ("max_bits", "單次位元上限", Int),
        ],
    },
    Section {
        name: "templates",
        title: "事件模板",
        keys: 1,
        many: false,
        columns: &[
            ("id", "ID", Text),
            ("name", "模板名稱", Text),
            ("kind", "適用類型", Text),
        ],
    },
    Section {
        name: "template_events",
        title: "事件模板的事件",
        keys: 2,
        many: false,
        columns: &[
            ("template", "模板 ID", Text),
            ("name", "事件名稱", Text),
            ("when", "條件", Text),
            ("value", "比較值", Any),
            ("hysteresis", "遲滯", Num),
            ("delay_ms", "持續時間 ms", Int),
            ("record", "僅紀錄", Bool),
            ("camera_id", "攝影機 ID", Text),
            ("pre_seconds", "事件前秒數", Int),
            ("post_seconds", "事件後秒數", Int),
        ],
    },
    Section {
        name: "tags",
        title: "點位與門檻警報",
        keys: 2,
        many: false,
        columns: &[
            ("plc", "PLC ID", Text),
            ("id", "ID", Text),
            ("name", "名稱", Text),
            ("table", "資料區", Text),
            ("address", "位址", Int),
            ("kind", "資料類型", Text),
            ("words", "字串暫存器數", Int),
            ("swap_bytes", "交換位元組", Bool),
            ("reverse_words", "反轉字序", Bool),
            ("scale", "倍率", Num),
            ("offset", "偏移", Num),
            ("deadband", "歷史死區", Num),
            ("history_ms", "歷史採樣週期 ms", Int),
            ("alarm.hihi", "HIHI", Num),
            ("alarm.hi", "HI", Num),
            ("alarm.lo", "LO", Num),
            ("alarm.lolo", "LOLO", Num),
            ("alarm.discrete", "離散警報觸發值", Bool),
            ("alarm.hysteresis", "遲滯", Num),
            ("alarm.delay_ms", "警報延時 ms", Int),
            ("alarm.camera_id", "警報攝影機 ID", Text),
            ("alarm.pre_seconds", "警報前秒數", Int),
            ("alarm.post_seconds", "警報後秒數", Int),
        ],
    },
    Section {
        name: "variables",
        title: "變數",
        keys: 1,
        many: false,
        columns: &[
            ("id", "ID", Text),
            ("name", "名稱", Text),
            ("kind", "資料類型", Text),
            ("formula", "公式", Text),
            ("deadband", "歷史死區", Num),
            ("history_ms", "歷史採樣週期 ms", Int),
        ],
    },
    Section {
        name: "parameters",
        title: "參數",
        keys: 1,
        many: false,
        columns: &[
            ("id", "ID", Text),
            ("name", "名稱", Text),
            ("kind", "資料類型", Text),
            ("value", "設定值", Any),
            ("min", "最小值", Num),
            ("max", "最大值", Num),
            ("deadband", "歷史死區", Num),
            ("history_ms", "歷史採樣週期 ms", Int),
        ],
    },
    Section {
        name: "events",
        title: "事件規則",
        keys: 3,
        many: false,
        columns: &[
            ("plc", "PLC ID", Text),
            ("tag", "點位 ID", Text),
            ("name", "事件名稱", Text),
            ("when", "條件", Text),
            ("value", "比較值", Any),
            ("hysteresis", "遲滯", Num),
            ("delay_ms", "持續時間 ms", Int),
            ("record", "僅紀錄", Bool),
            ("camera_id", "攝影機 ID", Text),
            ("pre_seconds", "事件前秒數", Int),
            ("post_seconds", "事件後秒數", Int),
        ],
    },
    Section {
        name: "uses",
        title: "點位套用的事件模板",
        keys: 3,
        many: true,
        columns: &[
            ("template", "模板 ID", Text),
            ("plc", "PLC ID", Text),
            ("tag", "點位 ID", Text),
            ("title", "填寫項目", Text),
            ("value", "值", Any),
        ],
    },
    Section {
        name: "images",
        title: "圖片庫",
        keys: 1,
        many: true,
        columns: &[
            ("id", "ID", Int),
            ("name", "名稱", Text),
            ("part", "分段", Int),
            ("data", "內容 Base64", Text),
        ],
    },
    Section {
        name: "styles",
        title: "共用樣式與套用條件",
        keys: 1,
        many: true,
        columns: &[
            ("id", "ID", Text),
            ("name", "樣式名稱", Text),
            ("state", "狀態", Text),
            ("condition", "事件順序", Int),
            ("plc", "條件 PLC ID", Text),
            ("tag", "條件點位 ID", Text),
            ("when", "條件", Text),
            ("value", "比較值", Any),
            ("any", "任一條件成立即可", Bool),
            ("more", "更多條件", List),
            ("look.text", "文字色", Text),
            ("look.fill", "填色", Text),
            ("look.border", "邊框色", Text),
            ("look.image", "圖片 ID", Int),
            ("look.back_image", "背景圖片 ID", Int),
            ("look.label", "顯示文字", Text),
            ("look.blink", "邊框閃爍", Bool),
            ("look.animation", "動畫", Text),
            ("look.seconds", "動畫秒數", Num),
            ("look.hidden", "隱藏", Bool),
        ],
    },
    Section {
        name: "groups",
        title: "點位群組",
        keys: 1,
        many: true,
        columns: &[
            ("id", "ID", Text),
            ("name", "群組名稱", Text),
            ("plc", "PLC ID", Text),
            ("tag", "點位 ID", Text),
        ],
    },
    Section {
        name: "pages",
        title: "圖控頁面",
        keys: 1,
        many: false,
        columns: &[
            ("id", "ID", Text),
            ("page.title", "頁面名稱", Text),
            ("page.width", "寬度", Int),
            ("page.height", "高度", Int),
            ("page.background", "背景色", Text),
            ("page.image", "背景圖片 ID", Int),
            ("page.image_fit", "圖片縮放", Text),
            ("page.fit", "縮放方式", Text),
        ],
    },
    Section {
        name: "widgets",
        title: "圖控圖元",
        keys: 2,
        many: false,
        columns: &[
            ("page", "頁面 ID", Text),
            ("key", "圖元名稱", Text),
            ("type", "類型", Text),
            ("plc", "PLC ID", Text),
            ("tag", "點位 ID", Text),
            ("points", "其他資料點", List),
            ("name", "文字內容", Text),
            ("x", "X", Num),
            ("y", "Y", Num),
            ("w", "寬", Num),
            ("h", "高", Num),
            ("angle", "旋轉角度", Num),
            ("style", "共用樣式 ID", Text),
            ("group", "群組", Text),
            ("go", "前往頁面 ID", Text),
            ("actions", "滑鼠事件動作", List),
            ("links", "連線圖元", List),
            ("locked", "鎖定", Bool),
            ("design.font", "字型", Text),
            ("design.size", "字級", Int),
            ("design.color", "文字顏色", Text),
            ("design.bold", "粗體", Bool),
            ("design.italic", "斜體", Bool),
            ("design.underline", "底線", Bool),
            ("design.strike", "刪除線", Bool),
            ("design.align", "水平對齊", Text),
            ("design.valign", "垂直對齊", Text),
            ("design.line", "行高", Num),
            ("design.spacing", "字距", Num),
            ("design.nowrap", "不自動換行", Bool),
            ("design.decimals", "小數位數", Int),
            ("design.on_text", "開啟時文字", Text),
            ("design.off_text", "關閉時文字", Text),
            ("design.image", "圖片 ID", Int),
            ("design.place", "圖片位置", Text),
            ("design.image_fit", "圖片縮放", Text),
            ("design.image_w", "圖片寬度", Int),
            ("design.image_h", "圖片高度", Int),
            ("design.gap", "圖文間距", Int),
            ("design.image_opacity", "圖片不透明度", Int),
            ("design.rotate", "圖片旋轉", Int),
            ("design.flip_x", "圖片左右翻轉", Bool),
            ("design.flip_y", "圖片上下翻轉", Bool),
            ("design.back", "背景色", Text),
            ("design.back_opacity", "背景不透明度", Int),
            ("design.back2", "漸層結束色", Text),
            ("design.back_angle", "漸層角度", Int),
            ("design.back_image", "背景圖片 ID", Int),
            ("design.back_fit", "背景圖片縮放", Text),
            ("design.back_image_opacity", "背景圖片不透明度", Int),
            ("design.border", "邊框色", Text),
            ("design.border_width", "邊框寬度", Int),
            ("design.border_style", "邊框樣式", Text),
            ("design.radius", "圓角", Int),
            ("design.padding", "內距", Int),
            ("design.shadow", "陰影", Bool),
            ("pipe.shape", "管線形狀", Text),
            ("pipe.points", "管線座標", List),
            ("pipe.width", "管線寬度", Num),
            ("pipe.color", "管線顏色", Text),
            ("pipe.line", "管線線型", Text),
            ("pipe.cap", "管線端點", Text),
            ("pipe.vertical", "先垂直再水平", Bool),
            ("pipe.wall", "管壁顏色", Text),
            ("pipe.wall_width", "管壁寬度", Num),
            ("pipe.opacity", "管線不透明度", Int),
            ("pipe.arrow_start", "起點箭頭", Bool),
            ("pipe.arrow_end", "終點箭頭", Bool),
            ("pipe.flow", "流動效果", Text),
            ("pipe.flow_reverse", "反向流動", Bool),
            ("video.camera", "影像攝影機 ID", Text),
            ("video.fit", "影像縮放", Text),
            ("video.bare", "影像隱藏名稱", Bool),
            ("video.radius", "影像圓角", Int),
            ("panel.title", "面板標題", Text),
            ("panel.size", "面板字級", Int),
            ("panel.back", "面板背景色", Text),
            ("panel.pens", "曲線", List),
            ("panel.group", "點位群組 ID", Text),
            ("panel.plain", "隱藏查詢列", Bool),
            ("panel.minutes", "時間範圍 分", Int),
            ("panel.low", "軸最小值", Num),
            ("panel.high", "軸最大值", Num),
            ("panel.plc", "面板 PLC ID", Text),
            ("panel.camera", "面板攝影機 ID", Text),
            ("panel.records", "包含事件紀錄", Bool),
            ("panel.bare", "隱藏標題", Bool),
        ],
    },
    Section {
        name: "users",
        title: "帳號",
        keys: 1,
        many: false,
        columns: &[
            ("name", "帳號", Text),
            ("role", "角色", Text),
            ("enabled", "啟用", Bool),
            ("password", "新密碼（匯出時留空）", Text),
        ],
    },
];

pub(super) fn section(name: &str) -> Option<usize> {
    SECTIONS.iter().position(|s| s.name == name)
}

// ---- Cells ----

/// Spreadsheets run text that starts like this as a formula. Such text gets a
/// leading apostrophe, which importing takes away again. A cell with just `""`
/// stands for text that is set but empty.
fn guarded(text: &str) -> bool {
    let rest = text.trim_start_matches('\'');
    rest.starts_with(['=', '+', '-', '@', '\t', '\r']) || rest == "\"\""
}
fn plain(text: &str) -> String {
    if text.is_empty() {
        "\"\"".into()
    } else if guarded(text) {
        format!("'{text}")
    } else {
        text.into()
    }
}
/// What a cell of type `Any` means when it is not just text.
fn special(text: &str) -> Option<Value> {
    match text.trim().to_ascii_lowercase().as_str() {
        "true" => Some(Value::Bool(true)),
        "false" => Some(Value::Bool(false)),
        _ => serde_json::from_str(text)
            .ok()
            .filter(|v: &Value| v.is_number() || v.is_string() && text != "\"\""),
    }
}
pub(super) fn write(value: Option<&Value>, kind: Type) -> String {
    match (value, kind) {
        (None, _) => String::new(),
        (Some(Value::String(text)), Any) if special(text).is_some() => {
            Value::String(text.clone()).to_string()
        }
        (Some(Value::String(text)), _) => plain(text),
        (Some(value), _) => value.to_string(),
    }
}
/// An empty cell is `None`, which removes the setting.
pub(super) fn read(cell: &str, kind: Type) -> Result<Option<Value>, &'static str> {
    let trimmed = cell.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let text = match cell.strip_prefix('\'') {
        Some(rest) if guarded(cell) => rest,
        _ if trimmed == "\"\"" => "",
        _ => cell,
    };
    let number = || trimmed.parse::<f64>().ok().filter(|n| n.is_finite());
    let whole = || {
        trimmed.parse::<i64>().ok().or_else(|| {
            number()
                .filter(|n| n.fract() == 0. && n.abs() < 9e15)
                .map(|n| n as i64)
        })
    };
    Ok(Some(match kind {
        Text | Note => Value::String(text.into()),
        Any => special(text).unwrap_or_else(|| Value::String(text.into())),
        Int => whole().ok_or("必須是整數")?.into(),
        Num => match trimmed.parse::<i64>() {
            Ok(n) => n.into(),
            Err(_) => number().ok_or("必須是數字")?.into(),
        },
        Bool => match trimmed.to_ascii_lowercase().as_str() {
            "true" | "1" | "是" => true,
            "false" | "0" | "否" => false,
            _ => return Err("必須是 true 或 false"),
        }
        .into(),
        List => serde_json::from_str::<Value>(trimmed)
            .ok()
            .filter(Value::is_array)
            .ok_or("必須是 JSON 陣列，例如 [\"text1\"]")?,
    }))
}

// ---- CSV ----

pub(super) fn line<'a>(out: &mut String, cells: impl IntoIterator<Item = &'a str>) {
    for (i, cell) in cells.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        if cell.contains([',', '"', '\n', '\r']) || cell.starts_with(' ') || cell.ends_with(' ') {
            out.push('"');
            out.push_str(&cell.replace('"', "\"\""));
            out.push('"');
        } else {
            out.push_str(cell);
        }
    }
    out.push_str("\r\n");
}

/// Every row with the number of its first line. Empty rows are left out.
pub(super) fn parse(text: &str) -> Result<Vec<(usize, Vec<String>)>, String> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut rows = Vec::new();
    let (mut row, mut cell) = (Vec::new(), String::new());
    let (mut number, mut start, mut quoted, mut opened) = (1, 1, false, 1);
    let mut chars = text.chars().peekable();
    loop {
        let next = chars.next();
        if quoted {
            match next {
                None => return Err(format!("第 {opened} 行的引號沒有結束")),
                Some('"') if chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                Some('"') => quoted = false,
                Some(c) => {
                    number += usize::from(c == '\n');
                    cell.push(c);
                }
            }
            continue;
        }
        match next {
            Some('"') if cell.is_empty() => {
                quoted = true;
                opened = number;
            }
            Some(',') => row.push(std::mem::take(&mut cell)),
            None | Some('\n' | '\r') => {
                row.push(std::mem::take(&mut cell));
                if row.iter().any(|c: &String| !c.trim().is_empty()) {
                    rows.push((start, std::mem::take(&mut row)));
                }
                row.clear();
                number += 1;
                start = number;
                if next.is_none() {
                    return Ok(rows);
                }
            }
            Some(c) => cell.push(c),
        }
    }
}

#[test]
fn cells_survive_a_round_trip() {
    let texts = [
        "",
        "a",
        "=1+1",
        "'=x",
        "''-5",
        "'quoted'",
        "-5°C",
        "\"\"",
        "true",
        "5",
        "a,\"b\"\nc",
        " x ",
        "\"5\"",
        "@home",
    ];
    for kind in [Text, Any] {
        for text in texts {
            let value = Value::from(text);
            let mut out = String::new();
            line(&mut out, [write(Some(&value), kind).as_str(), "end"]);
            let rows = parse(&out).unwrap();
            assert_eq!(rows.len(), 1, "{text}");
            assert_eq!(
                read(&rows[0].1[0], kind),
                Ok(Some(value)),
                "{text} {kind:?}"
            );
            assert!(
                !out.trim_start_matches('"')
                    .starts_with(['=', '+', '-', '@'])
            );
        }
    }
    for value in [Value::from(-5), Value::from(0.25), Value::from(true)] {
        assert_eq!(read(&write(Some(&value), Any), Any), Ok(Some(value)));
    }
    assert_eq!(read(" ", Int), Ok(None));
    assert_eq!(read("5.0", Int), Ok(Some(5.into())));
    assert_eq!(read("TRUE", Bool), Ok(Some(true.into())));
    for (cell, kind) in [
        ("1.5", Int),
        ("x", Num),
        ("yes", Bool),
        ("{}", List),
        ("inf", Num),
    ] {
        assert!(read(cell, kind).is_err());
    }
}

#[test]
fn rows_keep_their_line_numbers() {
    let rows = parse("\u{feff}#tags,,\r\n\r\na,\"x\ny\",1\n,,\nb,,2").unwrap();
    let lines: Vec<usize> = rows.iter().map(|r| r.0).collect();
    assert_eq!(lines, [1, 3, 6]);
    assert_eq!(rows[1].1, ["a", "x\ny", "1"]);
    assert!(parse("a,\"b").is_err());
}
