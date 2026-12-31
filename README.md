# Rust NVR / SCADA

依 [AGENTS.md](AGENTS.md) 分階段開發的監控服務。目前完成第一階段基礎服務，可在沒有攝影機或 PLC 的環境測試。尚未提供錄影、回放、工業通訊或圖控，64 路為容量規劃目標。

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

下一階段將以單台 RTSP 攝影機測試 GStreamer 插件、直接封裝錄影、分段索引和斷線重連。詳細驗收與後續開發順序見 AGENTS.md。
