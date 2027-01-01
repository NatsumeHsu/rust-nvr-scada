# 帳號、安全部署與負載驗證

## 啟用帳號模式

先停止服務並一致備份資料庫、錄影目錄及設定。升級時 SQLx 自動套用 0005，新增 users、audit 兩表。若要回復舊版，請一併還原升級前備份，避免舊程式繞過帳號授權。服務仍只監聽 127.0.0.1。使用固定工作目錄，避免誤建空白資料庫。

以下 Bash 範例假設已依 README 安裝 GStreamer，且已取得受信任 CA 核發、含 localhost 的憑證。請將私鑰與密碼存放在版本庫外。

```bash
cargo build --release --locked --features nvr
export NVR_TLS_CERT=/etc/rust-nvr-scada/fullchain.pem
export NVR_TLS_KEY=/etc/rust-nvr-scada/private.pem
read -rsp 'Admin password ' NVR_ADMIN_PASSWORD
export NVR_ADMIN_PASSWORD
./target/release/rust-nvr-scada config/local.toml
unset NVR_ADMIN_PASSWORD
```

首次啟動時以 admin 登入 https://localhost:8080/ 。設定檔可更改連接埠。憑證鏈與私鑰須同時提供 PEM 檔，只給其中之一會停止啟動。兩者皆省略時為本機 HTTP。更新憑證後重啟。不要將服務直接暴露於網際網路。

只有 users 為空時才會使用 NVR_ADMIN_PASSWORD。密碼為 12–256 個 UTF-8 位元組，建議使用密碼管理器產生。首次登入成功後移除該環境變數並重啟，另建備援管理員。既有帳號無法用此變數重設密碼。資料庫有帳號時停用所有舊權杖，監控程式也須改用登入 API。沒有帳號且未設初始密碼時，若已設定 NVR_HEALTH_TOKEN 則沿用 README 的權杖模式，否則自動建立 admin，初始密碼為 admin。正式部署請在首次啟動前指定 NVR_ADMIN_PASSWORD。舊權杖模式，該模式沒有個人稽核或管理頁。

|角色|允許操作|
|---|---|
|viewer|查看健康狀態、影音、SCADA、歷史資料與警報|
|operator|另可確認本機警報、讀取主機資源|
|admin|另可建立、停用帳號、更改角色、重設密碼及檢視稽核|

三種角色都不能寫入 PLC。帳號限 1–48 個英數、底線、句點或短橫線。管理員不可停用自己或降低自己權限。編輯時同名帳號會被更新，密碼留白則保留。請核對名稱後儲存。

## 安全與監控

- Argon2id 儲存加鹽密碼雜湊，rand 使用作業系統亂數產生 256 位元工作階段權杖。axum-server 與 rustls 提供 TLS，sysinfo 每五秒取樣主機 CPU、RAM、磁碟可用量、網路累計量與服務寫入量。容器中主機數據可能超出容器配額。管理頁按「更新」讀取最新樣本。
- POST /api/login 傳 JSON 欄位 name、password，回傳 token 和 role。全服務每分鐘最多 20 次登入嘗試，同時最多兩個密碼運算。最多 256 個記憶體工作階段，八小時到期。REST 使用 Authorization Bearer，SCADA WebSocket 在首個訊息傳 token。POST /api/logout 或服務重啟可撤銷工作階段。
- 變更帳號會撤銷該帳號工作階段。WebSocket 在下一次快照或心跳檢查，WebRTC 在封包迴圈檢查。已開始的 HTTP 回放可能繼續至該回應結束。
- GET /api/system 讀取資源。GET 及 POST /api/users 管理帳號，GET /api/audit 查看最近 100 筆 UTC 紀錄。記錄登入結果、登出、管理變更、受拒角色操作、警報確認、影音協商與影片請求。SQLite 紀錄未防竄改且不自動清除，需限制檔案存取、備份及監控容量。

## 服務安裝

**Linux**　建立無登入權限的 nvr 系統使用者與同名群組。將執行檔安裝到 /usr/local/bin/rust-nvr-scada。準備 /etc/rust-nvr-scada/local.toml、憑證及 service.env。環境檔每行一個 NAME=value，填入前述 TLS 路徑與必要的攝影機變數。首次啟動另加入初始密碼。環境檔限 root 讀寫，設定與私鑰限 root 和 nvr 群組讀取。將 [systemd 範本](../deploy/rust-nvr-scada.service) 安裝到 /etc/systemd/system/ 後執行下列指令。StateDirectory 會建立工作目錄。

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now rust-nvr-scada
sudo journalctl -u rust-nvr-scada -n 50
```

**Windows**　安裝相符的 GStreamer runtime，讓服務可找到 DLL 及外掛。在受保護的安裝目錄放置 rust-nvr-scada.exe、local.toml、[nvr.xml](../deploy/nvr.xml) 和重新命名為 nvr.exe 的 WinSW 2.x。建立 %ProgramData%\RustNvrScada，授予 LocalService 修改工作目錄、讀取程式與憑證的權限。用部署工具在本機 XML 的 service 節點內加入所需的 env 元素，例如 `<env name="NVR_TLS_CERT" value="C:\NVR\fullchain.pem"/>`。限制含秘密之 XML 的 ACL，勿提交。以系統管理員 PowerShell 執行 `.\nvr.exe install` 和 `.\nvr.exe start`。更新前執行 `.\nvr.exe stop` 並確認錄影已結束。兩平台都要檢查重啟、登入、錄影、索引與服務帳號存取範圍。

## 驗證範圍

Linux 除錯版執行 `python3 -B tests/accounts.py`，使用 OpenSSL 暫時憑證、Playwright 和 Chromium 驗證 HTTPS、角色、停用、工作階段撤銷、稽核與舊權杖隔離。systemd 單元以本機執行檔路徑替代後通過 user 模式語法檢查。Windows XML 已解析。兩平台尚未實際安裝服務或驗證開機自動啟動。

執行 `cargo build --features nvr` 後，以 `/usr/bin/python3 tests/load64.py` 在隔離的 Linux 環境測試。需 Python GI、GstRtspServer、x265enc、空閒的 18512 和 18513 連接埠及足夠暫存空間。單一合成來源透過 64 條本機 RTSP/TCP 連線輸出 1080p、15 FPS、H.265，設定每路 1024 kbps，錄影分段目標五秒。每輪執行 60 秒，以完整 MP4 位元組總數乘八除以索引時長總毫秒數估計每路平均 kbps，包含封裝開銷。第一輪平均 793.5 kbps，第二輪啟用 x265 strict-cbr。

第二輪每路完成 14 個片段，平均 893.9 kbps，錄影程序峰值常駐記憶體 101,152 KiB。因實際碼率仍低於規劃基準，第三輪以 `TEST_KBPS=1280 /usr/bin/python3 tests/load64.py` 提高合成來源的目標碼率。第二輪起各輪環境啟動時可用空間約 999 MB，服務有發出低磁碟空間警告。測試結束會自動刪除暫存錄影。

第三輪每路完成 14–15 個片段，平均 947.0 kbps，錄影程序峰值常駐記憶體 104,456 KiB。第四輪設定 TEST_KBPS=1800 以增加輸入負載。

第四輪 64 路均完成錄影，每路 13–14 個完整片段，每路平均 1,198.5 kbps，程序峰值常駐記憶體 109,776 KiB。以關機前最後一次取樣的 520,471,439 bytes 除以 60 秒，已完成檔案的總寫入量約 8.67 MB/s。另有一次 SQLite 片段索引更新耗時 1.22 秒，已成功更新一筆，後續需追蹤寫入延遲。這是短時間合成來源的結果，未測量逐幀缺漏或實體磁碟持續寫入速度。

上線前仍需以 64 台獨立攝影機、實際交換器和儲存設備進行長時間測試，量測錄影缺口、延遲、重連與磁碟用量，同時覆蓋慢速觀看者、PLC 和攝影機斷線、磁碟寫滿、異常終止、時鐘偏移及未授權存取。尚未驗證 24 小時連錄或 30 天保存。

## 索引寫入與連續性複測

SQLite 同時間只能有一個寫入者。錄影片段新增、完成與未完成索引隔離共用程序內的 FIFO 互斥鎖，取得鎖後才向連線池要求連線。檔案檢查與更名在鎖外進行，SCADA 和帳號操作仍使用原有連線池。此設計保留 WAL 和原有同步設定。慢寫入仍可能拖延後續片段。

每次片段開啟與完成的日誌輸出 index_us，單位為微秒。時間包含排隊、取得資料庫連線、SQL 執行，完成片段另含檔案大小查詢與更名。超過或等於一秒會發出警告。此數字不包含影像編碼或 GStreamer 匯流排等待，與 SQLx 的單一 SQL 耗時不同。

使用同一組 64 路合成來源，以 `TEST_KBPS=1800 /usr/bin/python3 tests/load64.py` 複測 60 秒。每路平均 1,425.9 kbps，程序峰值常駐記憶體 110,232 KiB。測試期間出現低磁碟空間警告。每路完成 14 個片段，共 896 個，沒有未完成或隔離片段。逐檔核對大小，並以每台攝影機相鄰片段的開始與前一段結束時間比較，未觀察到索引缺口或重疊。

|索引操作數|中位數|P95|P99|最大值|
|---:|---:|---:|---:|---:|
|1,792|119.5 ms|312.3 ms|420.0 ms|471.6 ms|

該次沒有超過一秒的操作。前次只記錄 SQL 慢查詢，兩次合成來源的實際流量也不同，無法由此量化改善幅度。相鄰索引連續無法證明每幀都可解碼、沒有掉幀，亦不包含第一段之前與最後一段之後的時間。
