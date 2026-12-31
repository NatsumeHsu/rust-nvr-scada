# Rust NVR / SCADA

依 [AGENTS.md](AGENTS.md) 分階段開發的監控服務。目前提供基礎服務、單台 RTSP 連續錄影、WebRTC 即時觀看和歷史回放。尚未提供工業通訊或圖控，64 路為容量規劃目標。

## 本機啟動

安裝 Rust stable、C 編譯器與平台建置工具。SQLx 會編譯 SQLite。以下為 Bash 範例，使用 OpenSSL 產生本次啟動的隨機權杖。

```bash
export NVR_HEALTH_TOKEN="$(openssl rand -hex 32)"
cargo run --locked -- config/example.toml
```

省略設定檔時，預設使用連接埠 8080 和工作目錄下的 monitor.db。可複製範例至 config/local.toml，修改後於命令列指定該檔。連接埠範圍為 1–65535，資料庫需指向可寫入的檔案，父目錄須已存在。啟動時自動執行 migrations 內的遷移，建立錄影索引、事件關聯表並啟用 WAL。

服務僅監聽 IPv4 loopback。權杖至少 32 個可見 ASCII 字元，不含空格。請由環境或秘密管理工具注入，勿提交至 Git。下列指令需在可取得相同權杖的 shell 執行。

```bash
curl -i -H "Authorization: Bearer $NVR_HEALTH_TOKEN" http://127.0.0.1:8080/health
```

成功讀取索引時回傳 200，缺少或錯誤權杖回傳 401，資料庫查詢失敗回傳 503。Ctrl+C 或 Unix SIGTERM 可停止服務並關閉連線池。此版本只供本機開發，尚無 TLS 或完整 RBAC，請勿轉發到外網。

## 驗證

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## 單台 RTSP 連續錄影

使用選配 GStreamer Rust bindings 直接封裝 H.264 或 H.265 影像，無需解碼或重編碼。Linux 建置需要 pkg-config、libgstreamer1.0-dev，執行需安裝 gstreamer1.0-plugins-base、gstreamer1.0-plugins-good 和 gstreamer1.0-plugins-bad。啟動會檢查必要插件。

1. 複製 config/example.toml 為 config/local.toml，取消整個 camera 區段的註解。設定攝影機 ID（英數、底線或連字號，1–64 字元）與允許的固定 IP。預設 TCP 和 H.264，可按來源選用 udp 或 h265。編碼需與實際來源一致。
2. 設定前述 NVR_HEALTH_TOKEN，另從環境提供 NVR_RTSP_URL（例如 rtsp://127.0.0.1:8554/test）。需要登入時另設 NVR_RTSP_USER 和 NVR_RTSP_PASSWORD。禁止將帳密嵌入 URL。只在隔離的可信攝影機網路使用，透過防火牆限制外連與重新導向。
3. 執行 `cargo run --locked --features nvr -- config/local.toml`。未啟用 nvr 的版本會拒絕含 camera 的設定。

每台攝影機只允許一個服務實例寫入。影片存於 recordings/<攝影機 ID>/，分段目標 1–3600 秒，預設 60 秒，實際長度依關鍵幀而定。關檔後才將 .mp4.part 原子更名並更新 SQLite。UTC 索引以首段開啟時刻和串流時間估算，尾段可能與媒體長度相差約一幀。發生錯誤會記錄警告並以 1 至 60 秒指數退避重試。下次啟動或重連時將同一攝影機未完成的 writing 紀錄標為 quarantined，保留原檔。尚未自動修復、重建遺失索引或清理磁碟，請監看可用空間。/health 僅檢查資料庫。

### Linux 斷線測試

另需 python3-gi、gir1.2-gst-rtsp-server-1.0、gstreamer1.0-plugins-ugly、FFmpeg 和 OpenSSL。測試使用本機 8554、18500 連接埠，強制停止再重啟模擬攝影機，檢查 SQLite 和 MP4，結束後清除測試目錄。

```sh
cargo test --workspace --features nvr
cargo build --features nvr
bash tests/reconnect.sh
```

## 監控中心

在服務所在電腦開啟 http://127.0.0.1:8080/（若修改 port，請跟著調整）。頁面內嵌於執行檔，更新 www 後需重新建置。輸入 NVR_HEALTH_TOKEN 並按「連線」。**這個權杖現在也授予即時觀看與歷史讀取權限**，如已提供給健康探針或其他人，升級前請更換。服務只適合受信任的本機環境。

- 即時影像需要啟用 nvr，來源為可供瀏覽器解碼的 H.264。GStreamer 將解析後的壓縮影像分到獨立佇列，錄影與所有觀看者共用一條 RTSP 連線。rtph264pay 重封裝為 RTP，webrtc-rs 處理協商與加密傳輸。慢速觀看者可能丟幀，需等下個關鍵幀。最多同時建立 16 個觀看會話，此為資源上限。攝影機重連後請重新點選即時影像。
- 預設使用 IPv4 ICE。需要中繼時，在瀏覽器 ICE 設定輸入 STUN 或 TURN URL 及必要的短效帳密。服務端可另設 NVR_STUN_URL、NVR_TURN_URL、NVR_TURN_USER、NVR_TURN_PASSWORD，服務端密碼不會傳給瀏覽器。設定 ICE 不會開放 HTTP 對外監聽。
- 歷史回放可查詢 1、6 或 24 小時，時間以瀏覽器時區呈現。點時間軸的綠色區域跳轉，或點清單從片頭播放。相鄰同攝影機片段間隔小於一秒會接續載入。頁面每次下載整個片段，較長片段需要更多等待時間和記憶體。
- H.265 來源目前只有錄影和回放。瀏覽器回放會請求伺服器以 FFmpeg 和 libx264 轉成 H.264。須在 PATH 安裝此工具，限制一次一個轉碼工作，不另存副本。

### HTTP 介面

所有 API 都需要 Authorization Bearer 權杖。時間為 Unix UTC 毫秒。

| 方法與路徑 | 用途 |
| --- | --- |
| POST /api/offer | 傳入 WebRTC offer JSON，回傳 answer。兩端先收集 ICE 候選位址 |
| GET /api/recordings?from=起點&to=終點 | 按時間列出重疊且已完成的錄影。最多 24 小時、2000 筆，超量請縮短區間 |
| GET /api/recordings/{id} | 依索引讀取 MP4，支援 Range。加上 ?h264=true 可將 H.265 串流轉碼，轉碼輸出不支援 Range |

### 多人驗證

在 Linux 準備上述斷線測試依賴、Chromium 和 Python Playwright，執行以下指令。使用本機 8554 與 18501 連接埠，請勿與斷線測試同時執行。若瀏覽器需要中繼，透過 TEST_ICE_URL、TEST_ICE_USER、TEST_ICE_PASSWORD 提供。

```sh
cargo build --locked --features nvr
python tests/viewers.py
```
