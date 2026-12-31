# AGENTS.md --- Rust NVR / SCADA

## 專案目標

建立跨平台、可長時間運行的 Rust NVR 與 SCADA 整合服務，提供即時影像轉發、連續錄影、歷史回放、工業通訊、警報與網頁圖控。優先降低 CPU、記憶體、網路及儲存成本，不犧牲必要的監控品質。

## 技術選型

-   Rust stable、Cargo workspace、Tokio、Axum、Serde、Tracing。
-   影音：GStreamer Rust bindings，RTSP/RTP、ONVIF、WebRTC、MP4/fMP4、HLS。
-   工業通訊：tokio-modbus（TCP/RTU）；OPC UA、MQTT 透過獨立 adapter 擴充。
-   資料庫：SQLx + SQLite（WAL）；高頻歷史資料保留可替換的儲存介面。
-   前端：HTML、CSS、JavaScript、SVG、WebSocket；即時影像使用 WebRTC。
-   不假設所有攝影機支援 H.265、ONVIF 或雙串流；啟動時驗證能力與原生插件。

## 架構與模組

``` text
src/
  main.rs
  config.rs
  core/       # lifecycle, event bus, health, clock
  nvr/        # camera, rtsp, relay, recorder, playback, retention
  scada/      # driver, scheduler, tag, alarm, historian
  storage/    # database, migrations, recording index
  web/        # API, authentication, WebSocket, signaling
www/          # dashboard, camera, playback, SVG editor
config/       # example configuration
 tests/       # integration and fault injection
```

NVR、SCADA 與 Web 各自獨立，透過有界 channel 與明確介面交換資料。單一設備故障不得阻塞其他設備。禁止在非同步執行緒直接進行長時間阻塞 I/O。

## NVR 規格

-   支援多攝影機、RTSP TCP/UDP、ONVIF 探索與設定、連線狀態、指數退避重連。
-   每台攝影機每種串流最多建立一條上游連線，供多個使用者共享；不因每個瀏覽器重複拉流。
-   主串流優先 H.265 直接 remux 錄影；子串流優先 H.264 WebRTC。必要時才轉碼，優先硬體加速並保留軟體 fallback。
-   WebRTC 使用相容的 RTP 封包與協商，支援 ICE/STUN/TURN；不得假設瀏覽器普遍支援 H.265。
-   錄影分支與播放分支使用獨立有界 queue；慢速觀看者不得阻塞錄影。過載、丟包、錄影缺口必須記錄並告警。
-   支援 24 小時連續錄影、排程、事件錄影、警報前後緩衝（預設前 30 秒、後 60 秒，可設定）。緩衝保存壓縮資料並從可解碼關鍵幀開始。
-   預設以 60 秒為目標分段，於適當關鍵幀切割；採用可恢復的分段封裝、暫存檔與完成後原子更名。啟動時修復或隔離未完成檔案並重建索引。
-   錄影索引包含 camera_id、UTC 起訖時間、codec、檔案路徑、大小、狀態與事件關聯。
-   支援時間軸查詢、回放、跳轉、匯出、錄影缺口顯示；H.265 歷史影像若瀏覽器不相容，按需轉碼為 H.264。
-   依保存天數及磁碟配額清除最舊非鎖定錄影；低磁碟空間告警；禁止刪除正在寫入或保護中的檔案。

## 容量與效能

-   預設規劃基準：64 台、24 小時、30 天、平均主串流 1024 kbps；此為容量試算基準，非已驗證吞吐量。
-   原始容量約 21.23 TB（十進位），保留 20% 空間時約需 26.54 TB，不含音訊與封裝開銷。
-   容量公式：GB = 平均 kbps × 3600 × 每日小時 × 天數 × 台數 / 8 / 1,000,000。
-   初始影像設定：主串流 1080p / 15 FPS / H.265 / VBR；子串流 720p / 10 FPS / H.264 / 512 kbps。實際碼率依場景調整。
-   優先在攝影機端編碼；不為降低容量而無條件重編碼。連續錄影不得因移動偵測而停止，除非明確切換錄影模式。
-   監測 CPU、RAM、網路吞吐、磁碟寫入、錄影缺口、重連次數、串流延遲、queue 深度。

## SCADA 規格

-   Device / Driver / Tag / Alarm / Historian 分離；支援多設備、多通道、可設定輪詢週期與 timeout。
-   Modbus 依設備、Unit ID、功能碼、位址及輪詢週期分組批次讀取；讀取上限：Coils/Discrete Inputs 2000 bits、Holding/Input Registers 125 registers，並尊重設備更低限制。
-   不盲目跨越大量空白位址；允許設定最大間隔與區塊長度；讀取失敗可拆分區塊診斷，避免無限重試。
-   支援 Bool、整數、浮點數、字串、byte/word order、倍率、偏移、品質碼、時間戳。
-   通訊失敗標記 Bad/Stale，不得將失敗資料當作 0 或正常值。其他設備及警報繼續運作。
-   警報支援 HIHI、HI、LO、LOLO、離散警報、遲滯、延時、確認、恢復及歷史紀錄。
-   歷史資料支援週期、變化量、deadband、批次寫入及保留政策。
-   SCADA 預設唯讀；控制寫入須明確啟用、授權、驗證及稽核，不得取代 PLC 安全聯鎖。
-   警報可關聯攝影機、鎖定事件錄影、通知前端；使用 UTC 時間戳並監測時鐘偏差。

## Web 與安全

-   REST API 管理設備、Tag、警報、錄影、設定與健康狀態；WebSocket 推送資料變更與事件；WebRTC signaling 獨立處理。
-   前端提供攝影機矩陣、歷史時間軸、SCADA SVG 圖控、趨勢、警報列表及系統狀態。
-   RBAC：admin、operator、viewer；所有 API、串流、回放與控制均須服務端授權。
-   密碼安全雜湊、TLS、輸入驗證、速率限制、路徑穿越與 SSRF 防護；攝影機 URL 限制於授權網段。
-   憑證由環境變數或秘密儲存提供，不得提交 Git 或輸出日誌。預設不公開監聽工業通訊埠。

## Agent 開發規則

-   先閱讀現有程式、Cargo.toml、設定及測試，再修改；不得無故重構無關模組。
-   優先簡潔、可維護、可測試的實作；不過度抽象，不硬編碼設備、IP、Tag 或帳密。
-   設定須有範例、預設值及驗證；不得假造已完成的功能或測試結果。
-   使用 Result 與結構化錯誤；服務路徑避免 unwrap/expect；確保 graceful shutdown、資源釋放與錄影收尾。
-   新功能附單元測試或整合測試；執行 cargo fmt --all、cargo clippy --workspace --all-targets -- -D warnings、cargo test --workspace。原生依賴或設備缺失時明確說明未驗證項目。
-   不自行新增不必要的外部服務；重大依賴、破壞性 API、資料遷移及安全策略變更須說明理由。
-   完成後回報變更檔案、測試結果、限制與下一步。

## 實作順序與驗收

1.  基礎服務、設定、日誌、健康檢查與資料庫遷移。
2.  單台 RTSP 接收、直接錄影、分段索引與斷線重連。
3.  WebRTC 共享轉發、網頁播放與歷史回放。
4.  多攝影機、配額清理、斷電恢復及長時間壓力測試。
5.  Modbus 批次讀取、Tag 品質、警報與 Historian。
6.  SVG 圖控、趨勢及 SCADA/NVR 事件整合。
7.  權限、安全、部署文件及 64 台目標負載驗證。

每階段必須可獨立執行與測試。驗收包含攝影機斷線、PLC 斷線、慢速觀看者、磁碟滿、非正常終止、時鐘偏差與未授權存取。效能目標以實測報告為準，不宣稱未驗證的 64 路支援能力。
