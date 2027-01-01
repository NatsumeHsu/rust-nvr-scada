# SCADA 操作與測試

這一版只讀取設備。警報確認只更新本機資料庫，沒有 PLC 寫入端點，也不取代現場安全聯鎖。只在獲授權且隔離的設備網路使用。HTTP 維持本機監聽。

## 啟動

[範例設定](../config/scada.toml) 預期本機 1502 埠有測試設備。先核對設備手冊中的位址、功能碼、量程與位元組順序。沒有回應時，系統會記錄 Bad。下列 Bash 指令產生臨時權杖。持續部署應由秘密管理工具注入。

```sh
export NVR_HEALTH_TOKEN="$(openssl rand -hex 32)"
export SCADA_READ_TOKEN="$(openssl rand -hex 32)"
export SCADA_ACK_TOKEN="$(openssl rand -hex 32)"
cargo run --locked -- config/scada.toml
```

SCADA 不需要 GStreamer。要同時錄影，請把攝影機和 SCADA 放在同一份設定，依 README 設定攝影機環境變數，使用 `cargo run --locked --features nvr -- config/local.toml`。同一資料庫只啟動一個服務。設定未包含 scada 時不啟動工業輪詢。

三個權杖各自使用至少 32 個可見、不含空白的 ASCII 字元。NVR_HEALTH_TOKEN 僅用於原有的健康、攝影機與錄影服務。若 SCADA_READ_TOKEN 未設定、不合規或與 NVR 共用，SCADA API 不會註冊。省略 SCADA_ACK_TOKEN 或使用重複權杖會停用確認。請限制確認權杖的持有人，目前僅記錄確認時間及警報編號，尚無個人帳號歸屬。

## 通訊與 Tag

每個 [[scada.devices]] 定義一條獨立工作通道。tcp 填入固定 IP 與埠，serial 填入作業系統的串口名稱，兩者擇一。RTU 使用 8 位資料，預設 9600 baud、none 同位檢查、1 個停止位元。支援 even、odd 及 2 個停止位元。站號 unit 設在 PLC，每個通道僅使用一個站號，預設 1，RTU 1–247、TCP 1–255。不同通道並行，同一通道依到期時間序列化請求。

| 欄位 | 語意 |
|---|---|
| id | 通道 ID 全域唯一。Tag ID 在通道內唯一。允許 1–64 個英數字、底線、連字號或點 |
| period_ms | 預設 1000，允許 20–86400000。由 PLC 統一設定，所屬 Tag 共用 |
| timeout_ms | 每次連線和讀取合計的逾時，預設 1000，允許 10–60000 |
| table | coil、discrete、holding、input 分別對應唯讀功能碼 01、02、03、04 |
| address | 從 0 起算，最多 65535。請先把手冊中的編號換算成通訊位址 |
| kind | bool、u16、i16、u32、i32、f32、f64、string。位元表只接受 bool。暫存器 bool 以非零為真 |
| words | string 必填的暫存器數量。按 UTF-8 解碼並移除尾端 NUL |
| swap_bytes、reverse_words | 分別交換每個 16 位元字內的位元組與反轉字序，預設皆為 false |
| scale、offset | 數值轉換為原始值乘以 scale 再加 offset，預設 1 和 0 |

批次會依 PLC 通道及功能碼分組，再按位址合併。max_gap 預設 0。max_registers 上限 125，max_bits 上限 2000，請依設備規格調低。包含 2–8 個 Tag 的批次收到 Modbus 例外時，逐項診斷一次。逾時會丟棄連線，下一次排程再連線。

## 品質、警報和歷史

- Good 表示有效值。通訊失敗、無效字串或非有限浮點數為 Bad。啟動後尚未更新的舊值，或超過三個輪詢週期加一次逾時的有效值，查詢時標示 Stale。Bad 和 Stale 的目前值均為 null。
- 門檻使用換算後的工程值。HIHI、HI、LO、LOLO 各自獨立，高警報在大於等於門檻時觸發，低警報在小於等於門檻時觸發。hysteresis 決定恢復界線。布林使用 discrete 指定觸發值。delay_ms 為觸發延時，無效讀值會取消待觸發計時並保留既有警報。確認與恢復分開記錄。管理員可在「設備管理」的 Tag 表單設定條件、遲滯、延時與關聯攝影機，重啟服務後生效。
- 每個 Tag 另可用 events 設定最多 20 條事件，任何類型都適用。when 可為 ge、le（數值）、eq、ne（數值、布林、文字）、change（數值改變）與 bad（讀取失敗）。hysteresis 只用於 ge、le。delay_ms 為條件須持續的時間。record 為 true 時只留紀錄，不產生警報也不需確認。change 一律為紀錄，數值 Tag 必須以 value 指定最小變化量。事件也可指定 camera_id、pre_seconds 與 post_seconds。name 在同一個 Tag 內不可重複，會顯示為警報等級。
- bad 可用來偵測 PLC 斷線，例如 `events=[{name="通訊中斷",when="bad",delay_ms=5000}]`。每個 Tag 各自產生警報，同一台 PLC 建議只選一個 Tag 設定。沒有任何 Tag 的 PLC 不會連線，也不會產生事件。
- 啟動時，條件已移除的未結束警報會自動結束。
- SQLite 遷移 0010 在 alarms 新增 record 欄位，並新增 scada_styles。套用後無法直接改用舊版執行檔，升級前請先備份資料庫。
- SQLite 遷移 0003 新增 tag_current、tag_history、alarms。讀取批次經 128 批容量的佇列交給單一寫入工作，每批在同一交易中更新。交易失敗會記錄錯誤，未提交的樣本沒有磁碟重送佇列。
- 歷史保留首次樣本、品質變化和達到 deadband 的變化，與上次保存值比較。history_ms 預設 60000，期滿後保存下一次樣本。保留期限預設停用。設定 scada.retention_days 後，有新樣本時每分鐘最多清除 10000 筆過期歷史值，不清除警報紀錄。

## HTTP API

以 Authorization Bearer 傳入對應權杖。時間使用 UTC Unix 毫秒。下列路徑均位於 /api/scada。

| 方法與路徑 | 用途 |
|---|---|
| GET /tags | 目前值與品質，可用 device、offset 分頁，每頁最多 2000 筆 |
| GET /history | 必填 device、tag、from、to，包含起點、排除終點。超過 2000 筆回傳 413，請縮小時間區段 |
| GET /alarms | 活動警報優先，其次按編號遞減，可用 device、offset 分頁 |
| GET、POST /layout | 讀取或儲存圖控配置。儲存需管理員或確認權杖 |
| GET、POST /styles | 讀取或儲存共用樣式，權限同上 |
| POST /alarms/{id}/ack | 使用確認權杖。成功回傳 204，已確認或找不到回傳 409 |

在能讀取相同環境變數的終端機查詢。

```sh
curl -fsS -H "Authorization: Bearer $SCADA_READ_TOKEN" 'http://127.0.0.1:8080/api/scada/tags?device=line1'
curl -fsS -H "Authorization: Bearer $SCADA_READ_TOKEN" 'http://127.0.0.1:8080/api/scada/alarms'
```

## 驗證範圍

Linux 上的 tests/modbus.py 使用回送 TCP 和偽終端串口，從實際 Modbus 訊框檢查唯讀功能碼、從站、起始位址與批次長度。測試會中斷 TCP 連線、重啟服務並模擬設備拒絕批次請求。虛擬串口無法驗證 RS-485 收發切換、現場配線、設備特有暫存器或實機吞吐量。
