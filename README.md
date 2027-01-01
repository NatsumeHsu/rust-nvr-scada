# Rust NVR / SCADA

依 [AGENTS.md](AGENTS.md) 分階段開發的監控服務。目前提供基礎服務、多台 RTSP 連續錄影、WebRTC 即時觀看、歷史回放、唯讀 Modbus SCADA、SVG 圖控及警報事件錄影。64 路為容量規劃目標。

第七階段新增帳號權限、HTTPS、稽核與資源監控。以下本機範例使用相容的權杖模式。

## Windows 啟動與設定

雙擊 start.bat 執行已建置的正式版（`cargo build --release --locked --features nvr`）。預設使用 monitor.db，網址為 http://127.0.0.1:1531/ 。要改用其他連接埠，執行 `.\start.bat -p 1600`，只影響這次執行。全新資料庫在沒有提供初始密碼及舊權杖時建立 admin 帳號，預設密碼為 admin。可從「系統管理」修改密碼。

- system_settings.config_toml 儲存連接埠、recording_dir、攝影機、錄影與保存政策、PLC、Tag、警報及歷史資料設定。首次可從 config/local.toml 匯入。指定設定檔執行一次（例如 `.\start.bat config\local.toml`）會更新該資料庫的整份設定。後續無參數啟動從資料庫載入。使用其他資料庫路徑請保留 local.toml 指向該檔案。
- 首次加入攝影機時，依 env_prefix 提供 URL、USER、PASSWORD 環境變數（預設 NVR_RTSP_URL、NVR_RTSP_USER、NVR_RTSP_PASSWORD）。連線資料以 AES-256-GCM 加密存入 camera_connections，匯入後即可移除環境變數。備份時另行保管資料庫旁的 .key 金鑰檔，僅授權服務帳號存取。錄影檔依 recording_dir 落盤，既有檔案不會自動搬移。
- 「設備管理」除了 PLC 的點位，還有三種設定，和點位一樣可用於圖控、趨勢、警報與 CSV：
  - 變數：以公式由其他點位計算，例如 `({1/2} + {1/3}) / 2`，每秒更新。用到的點位讀取失敗時，變數也標記為 Bad。
  - 參數：由人設定的值，可用於公式和事件的比較值。操作員可在執行畫面修改，立即生效並留下操作紀錄。參數只存在本系統，不會寫入 PLC。
  - 事件模板：一組可套用到多個點位的事件。比較值可留給每個點位自行填寫。修改模板後，所有套用的點位一起更新。
- 「設備管理」與 CSV 匯入的變更在儲存後立即套用，不需要重新啟動服務。沒有變更的攝影機繼續錄影，沒有變更的 PLC 繼續讀取；只改點位時沿用原本的 PLC 連線。連線方式有變更的設備會重新連線，攝影機會先完成正在寫入的檔案。被移除的條件或點位，其未結束的警報隨即結束。連接埠、recording_dir、program_dir 與資料庫路徑仍在啟動時決定。
- 事件條件「0 變 1」「1 變 0」只在看到變化時發生，訊號回復時結束。遲滯是恢復前要多退回的量：大於等於 80、遲滯 2，要降到低於 78 才恢復。
- scada_layout 儲存共用圖控。管理員可將舊瀏覽器配置按「儲存至資料庫」匯入。執行 python tests/settings.py 可用隔離資料庫驗證初始化與重啟。

## 本機啟動

安裝 Rust stable、C 編譯器與平台建置工具。SQLx 會編譯 SQLite。以下為 Bash 範例，使用 OpenSSL 產生本次啟動的隨機權杖。

```bash
export NVR_HEALTH_TOKEN="$(openssl rand -hex 32)"
cargo run --locked
```

省略設定檔時，預設使用連接埠 1531 和工作目錄下的 monitor.db。`-p 連接埠` 優先於設定檔與資料庫的設定，不會被儲存，可與設定檔一起使用。需要設定檔時，自行建立 config/local.toml，並於命令列指定該檔。連接埠範圍為 1–65535，資料庫需指向可寫入的檔案，父目錄須已存在。啟動時自動執行 migrations 內的遷移，建立錄影索引、事件關聯表並啟用 WAL。

服務僅監聽 IPv4 loopback。權杖至少 32 個可見 ASCII 字元，不含空格。請由環境或秘密管理工具注入，勿提交至 Git。下列指令需在可取得相同權杖的 shell 執行。

```bash
curl -i -H "Authorization: Bearer $NVR_HEALTH_TOKEN" http://127.0.0.1:1531/health
```

成功讀取索引時回傳 200，缺少或錯誤權杖回傳 401，資料庫查詢失敗回傳 503。Ctrl+C 或 Unix SIGTERM 可停止服務並關閉連線池。此處為舊權杖模式，請勿轉發到外網。

## 驗證

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## 單台 RTSP 連續錄影

使用選配 GStreamer Rust bindings 直接封裝 H.264 或 H.265 影像，無需解碼或重編碼。Linux 建置需要 pkg-config、libgstreamer1.0-dev，執行需安裝 gstreamer1.0-plugins-base、gstreamer1.0-plugins-good 和 gstreamer1.0-plugins-bad。啟動會檢查必要插件。

1. 建立 config/local.toml，加入 [camera] 區段，寫法可參考 [tests/integrated.toml](tests/integrated.toml) 的 [[cameras]]。設定攝影機 ID（英數、底線或連字號，1–64 字元）與允許的固定 IP。預設 TCP 和 H.264，可按來源選用 udp 或 h265。編碼需與實際來源一致。
2. 設定前述 NVR_HEALTH_TOKEN，另從環境提供 NVR_RTSP_URL（例如 rtsp://127.0.0.1:8554/test）。需要登入時另設 NVR_RTSP_USER 和 NVR_RTSP_PASSWORD。禁止將帳密嵌入 URL。只在隔離的可信攝影機網路使用，透過防火牆限制外連與重新導向。
3. 執行 `cargo run --locked --features nvr -- config/local.toml`。未啟用 nvr 的版本會拒絕含 camera 的設定。

每台攝影機只允許一個服務實例寫入。影片存於 recordings/<攝影機 ID>/，分段目標 1–3600 秒，預設 60 秒，實際長度依關鍵幀而定。關檔後才將 .mp4.part 原子更名並更新 SQLite。UTC 索引以首段開啟時刻和串流時間估算，尾段可能與媒體長度相差約一幀。發生錯誤會記錄警告並以 1 至 60 秒指數退避重試。攝影機斷線時先完成正在寫入的檔案。影片每秒寫入一個可讀取的區段，正常關檔後仍是一般 MP4；服務當機或斷電時，下次啟動以 FFmpeg 復原未完成的 .mp4.part，通常只少最後 1 至 2 秒。無法復原的檔案標為 quarantined 並保留。啟動時也會重建完整 MP4 的遺失索引。區段寫入需要 GStreamer 1.20 以上。/health 僅檢查資料庫。

### Linux 斷線測試

另需 python3-gi、gir1.2-gst-rtsp-server-1.0、gstreamer1.0-plugins-ugly、FFmpeg 和 OpenSSL。測試使用本機 8554、18500 連接埠，強制停止再重啟模擬攝影機，檢查 SQLite 和 MP4，結束後清除測試目錄。

```sh
cargo test --workspace --features nvr
cargo build --features nvr
bash tests/reconnect.sh
```

## 監控中心

在服務所在電腦開啟 http://127.0.0.1:1531/（若修改連接埠，請跟著調整）。頁面內嵌於執行檔，更新 www 後需重新建置。輸入 NVR_HEALTH_TOKEN 並按「連線」。**這個權杖現在也授予即時觀看與歷史讀取權限**，如已提供給健康探針或其他人，升級前請更換。服務只適合受信任的本機環境。

- 即時影像需要啟用 nvr，來源為可供瀏覽器解碼的 H.264。GStreamer 將解析後的壓縮影像分到獨立佇列，錄影與所有觀看者共用一條 RTSP 連線。rtph264pay 重封裝為 RTP，webrtc-rs 處理協商與加密傳輸。慢速觀看者可能丟幀，需等下個關鍵幀。最多同時建立 64 個觀看會話，此為資源上限。攝影機重連後請重新點選即時影像。
- 預設使用 IPv4 ICE。需要中繼時，在登入畫面的「影像連線設定」輸入 STUN 或 TURN URL 及必要的短效帳密。服務端可另設 NVR_STUN_URL、NVR_TURN_URL、NVR_TURN_USER、NVR_TURN_PASSWORD，服務端密碼不會傳給瀏覽器。設定 ICE 不會開放 HTTP 對外監聽。
- 歷史回放可查詢 1、6 或 24 小時，時間以瀏覽器時區呈現。點時間軸的綠色區域跳轉，或點清單從片頭播放。相鄰同攝影機片段間隔小於一秒會接續載入。頁面每次下載整個片段，較長片段需要更多等待時間和記憶體。
- H.265 來源目前只有錄影和回放。瀏覽器回放會請求伺服器以 FFmpeg 和 libx264 轉成 H.264。須在 PATH 安裝此工具，限制一次一個轉碼工作，不另存副本。

### HTTP 介面

登入以外的 REST API 都需要 Authorization Bearer 權杖。時間為 Unix UTC 毫秒。

| 方法與路徑 | 用途 |
| --- | --- |
| GET /api/cameras | 設定中的攝影機 ID |
| GET /api/archive-cameras | 有完整錄影的攝影機 ID |
| POST /api/offer?camera=攝影機ID | 傳入 WebRTC offer JSON，回傳 answer。兩端先收集 ICE 候選位址 |
| GET /api/recordings?from=起點&to=終點&camera=攝影機ID | 按時間列出重疊且已完成的錄影。最多 24 小時、2000 筆，超量請縮短區間 |
| GET /api/recordings/{id} | 依索引讀取 MP4，支援 Range。加上 ?h264=true 可將 H.265 串流轉碼，轉碼輸出不支援 Range |

### 多人驗證

在 Linux 準備上述斷線測試依賴、Chromium 和 Python Playwright，執行以下指令。使用本機 8554 與 18501 連接埠，請勿與斷線測試同時執行。若瀏覽器需要中繼，透過 TEST_ICE_URL、TEST_ICE_USER、TEST_ICE_PASSWORD 提供。

```sh
cargo build --locked --features nvr
python tests/viewers.py
```

## 多路錄影與矩陣

沿用單台的啟動指令。可保留舊版 [camera]，或在 config/local.toml 每台寫一段 [[cameras]]。範例見 [tests/integrated.toml](tests/integrated.toml)。每個 env_prefix 會讀取對應的 _URL、_USER、_PASSWORD 環境變數，例如 FRONT_URL、FRONT_USER、FRONT_PASSWORD。省略前綴會沿用 NVR_RTSP。設定最多 64 台，ID 不分大小寫須唯一，重複來源 URL 會在啟動前拒絕。啟動後每台攝影機有獨立的重連、佇列、錄影和即時轉發工作。

選取攝影機會同步切換歷史查詢。選取 4、9、16、36 或 64 格會從選定攝影機依 ID 循環排列，每台只顯示一次。空格不建立連線。單畫面和矩陣共用全服務 64 個 WebRTC 會話上限。需要同時檢視的攝影機應提供相容的 H.264 來源。

## 保存與復原

- 以固定工作目錄啟動，使用專屬的 recordings 目錄與 SQLite 資料庫。禁止使用符號連結作為錄影根目錄或攝影機目錄。檔案鎖阻止兩個錄影服務同時管理同一目錄。
- 啟動時與新增攝影機時掃描該攝影機的目錄。請安裝 FFmpeg（含 ffprobe），供服務復原中斷的影片並辨識遺失索引的 MP4。重建耗時依檔案數量而異。缺少原始時間時，用修改時間和媒體長度估算 UTC 起訖。重建的片段預設鎖定。未完成的 .part 會復原為 MP4；沒有可讀內容的留在原處並於資料庫隔離，不再重試。無法辨識的檔案保留並記錄警告。
- 預設不刪除檔案。設定 [storage] 的 retention_days（1–36500 天）或 quota_bytes（正整數）後，或在「設備管理」的「錄影保存」填寫後立即生效。啟動、變更保存設定時及每分鐘檢查整個資料庫。任一條件成立即可刪除，每輪最多檢查 256 個最舊候選片段。容量計入全部完整錄影，包含受保護的檔案。即使攝影機已從設定移除，舊錄影仍適用全域政策。
- 清理僅處理錄影器命名且大小符合索引的完整 MP4，跳過寫入中、已隔離、鎖定和事件關聯片段。刪除前以 SQLite 寫入交易再次檢查。low_space_bytes 預設 1,000,000,000，只發出低空間警告。使用 fs2 查詢檔案系統剩餘容量。請為暫存檔、資料庫與受保護片段保留額外空間。
- 刪除無法復原。啟用自動清理前請先備份並確認保存需求。

### 多路驗證

Linux 測試沿用前述 RTSP、FFmpeg 和瀏覽器測試依賴。請在容量足夠的測試磁碟執行，兩個腳本都使用暫存目錄。每路合成影片大約每秒 100 KB，另需編碼端 CPU。負載測試會刻意終止測試程序並移除一筆測試索引，再啟動驗證。

```sh
cargo build --locked --features nvr
python tests/matrix.py
python tests/soak.py --count 4 --seconds 120
```

矩陣測試使用 18504、18700–18703。故障測試使用 18503、18600 起的連接埠。可依測試主機資源增加 --count 和 --seconds，後者是重啟後的觀測秒數。


## 唯讀 SCADA

預設不連接 PLC。可用 [tests/scada.toml](tests/scada.toml) 連接本機 Modbus TCP 模擬器，或將其中的 scada 設定加入現有的 config/local.toml。支援 Modbus TCP 與 RTU、批次讀取、品質碼、警報與歷史資料。資料查詢與警報確認各用獨立的環境權杖，不提供 PLC 寫入介面。

Linux 可用以下指令啟動隔離的 TCP 與虛擬串口整合測試，不需要實體 PLC 或攝影機。

```sh
cargo build --locked
python3 tests/modbus.py
```

## 整合監控中心

[整合設定範例](tests/integrated.toml) 將 line1 的溫度警報連到 gate 攝影機。使用前先設定權杖和影像來源。啟動後在同一網頁切換「影像監控」和「SCADA 圖控」，可編輯 SVG 配置、查閱趨勢、確認警報，並查看對應的攝影機或受保護錄影。

```sh
cargo run --locked --features nvr -- config/local.toml
```
