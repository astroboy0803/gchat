# gchat

以純 Rust 實作的極簡跨平台 CLI 工具，透過 Google 官方原版 Chrome 與原廠 Chrome DevTools Protocol（`--remote-debugging-pipe`，不開任何 TCP 監聽埠）操作 `gemini.google.com`，讓 `agy`、`codex` 或其他終端機 AI Agent 安全、輕量、極省 Token 地進行一次性問答、持續多輪對話與嚴格模型切換。

## 核心特性

- **最小信任鏈**：僅依賴 Google 官方原版 Chrome 與 4 個主流 Rust 套件（`clap`、`serde`、`serde_json`、`libc`，鎖定 `Cargo.lock`），不依賴小眾逆向庫、瀏覽器擴充或第三方自動化框架。
- **零明文帳密交給 AI**：登入由使用者親手在隔離的專用 Chrome Profile（`chmod 700`）中完成；AI 僅透過純 CLI 取得精簡文字或 JSON 回覆。
- **零常駐網路埠**：透過 `--remote-debugging-pipe` 經父子行程匿名管線溝通 CDP，不開 `9222` 監聽埠、無公網暴露面。
- **跨平台（macOS ARM64 ＋ Linux ARM64/x86_64）**：macOS 本機與無頭 Linux 伺服器共用同一份原始碼。
- **短命按需背景 Daemon ＋ 10 秒節流閘門**：不同對話可在背景同一個無頭 Chrome 多分頁並發執行，全域預設每 10 秒放行 1 個新請求（`--min-interval-secs 10`），同一個 `session_id` 自動串行保護脈絡，閒置預設 120 秒（`--idle-secs 120`）自動關閉 Chrome。
- **嚴格防靜默降級**：指定模型不可用或切換失敗立即 fail-fast（結束碼 `6` / `8`），絕不靜默改用其他模型。

---

## 1. 安裝（Homebrew 或 GitHub Releases 單檔）

### 前置需求

- **macOS**：已安裝 [Google Chrome](https://www.google.com/chrome/)（預設偵測 `/Applications/Google Chrome.app/Contents/MacOS/Google Chrome`）。
- **無頭 Linux（ARM64 / x86_64）**：已安裝 Google Chrome 或系統 Chromium；首次登入時另需臨時虛擬畫面套件：
  ```bash
  sudo apt-get update && sudo apt-get install -y xvfb x11vnc novnc websockify
  ```

### macOS（Apple Silicon / ARM64）

使用 Homebrew（直接下載 GitHub Release 的執行檔並核對 SHA-256，不需要 Rust）：

```bash
brew tap astroboy0803/tap
# 請先檢視 Formula/gchat.rb 內容，確認下載來源與 SHA-256
brew trust --formula astroboy0803/tap/gchat
brew install astroboy0803/tap/gchat
```

或手動下載單檔：

```bash
VERSION=v0.2.0
curl -fLO "https://github.com/astroboy0803/gchat/releases/download/${VERSION}/gchat-darwin-arm64"
curl -fLO "https://github.com/astroboy0803/gchat/releases/download/${VERSION}/gchat-darwin-arm64.sha256"
shasum -a 256 -c gchat-darwin-arm64.sha256

mkdir -p ~/.local/bin
mv gchat-darwin-arm64 ~/.local/bin/gchat
chmod +x ~/.local/bin/gchat
rm -f gchat-darwin-arm64.sha256
gchat --version
```

### Linux（ARM64 無頭伺服器）

```bash
VERSION=v0.2.0
curl -fLO "https://github.com/astroboy0803/gchat/releases/download/${VERSION}/gchat-linux-arm64"
curl -fLO "https://github.com/astroboy0803/gchat/releases/download/${VERSION}/gchat-linux-arm64.sha256"
sha256sum -c gchat-linux-arm64.sha256

mkdir -p ~/.local/bin
mv gchat-linux-arm64 ~/.local/bin/gchat
chmod +x ~/.local/bin/gchat
rm -f gchat-linux-arm64.sha256
gchat --version
```

> 若 `~/.local/bin` 尚未加入 `PATH`，可在 `~/.zshrc` 或 `~/.bashrc` 加入：`export PATH="$HOME/.local/bin:$PATH"`。
> 如需從原始碼編譯（含 Linux x86_64）：`cargo build --release --locked --bin gchat`。

---

## 2. 首次登入（零明文帳密交給 AI）

### macOS 本機

```bash
gchat login
```

1. 會開啟一個獨立的隔離 Google Chrome 視窗（Profile 存於 `~/.local/share/gchat/profile`，權限 `0700`）。
2. 在視窗內親手登入 Google 帳號並確認可進入 `https://gemini.google.com/app`。
3. 關閉視窗後 `gchat login` 即返回結束碼 `0`，之後所有 `models` / `ask` 都在背景無頭執行。

### 無頭 Linux 伺服器（SSH 隧道 ＋ 臨時 noVNC）

1. 在**本機電腦**建立僅綁定本機的 SSH 隧道連上遠端 Linux 伺服器：
   ```bash
   ssh -L 6080:127.0.0.1:6080 <user>@<server>
   ```
2. 在**遠端 Linux 伺服器**執行：
   ```bash
   gchat login
   # 若需指定自訂 noVNC 埠（預設 6080）：
   # gchat login --novnc-port 6081
   ```
3. 在本機瀏覽器開啟 `http://127.0.0.1:6080/vnc.html`，親手完成 Google 帳號登入與 2FA。
4. 登入完成後關閉瀏覽器視窗（或於終端按 `Ctrl+C`），臨時 `xvfb` / `x11vnc` / `novnc` 會自動清理、不常駐。
5. 日常對話預設使用 `--headless=new`；若特定無頭環境被擋，可加上全域參數 `--xvfb` 改以虛擬有頭模式執行。

---

## 3. 基本操作與實戰範例

### 查看可用模型

```bash
gchat models
gchat --json models
```

輸出會列出每個模型的實際名稱、目前選中狀態（`selected`）與可用狀態（`available`），例如鎖定／未開放的模型會標示 `available: false`。

### 一次性問答（不寫入 `sessions.json`）

```bash
gchat ask --once "用三句話解釋 Rust 的所有權規則"
gchat --json ask --once --model "氦" "請只回覆 OK"
```

### 持續多輪對話與中途切換模型

```bash
# 第 1 輪：開新持續性對話（指定模型，取得 session_id）
gchat --json ask --model "氦" "請記住暗號 BETA-9，只要回覆：已記住"
# 回傳範例：
# {"session_id":"s_1797302777_1","model":"氦","conversation_url":"https://gemini.google.com/app/...","text":"已記住","warnings":[]}

# 第 2 輪：延續同一個 session（沿用上一輪模型）
gchat ask --session s_1797302777_1 "把剛剛的規則整理成 3 個重點"

# 第 3 輪：同一個 session 中途切換為思考模型，並驗證脈絡延續
gchat --json ask --session s_1797302777_1 --model "Neon" "請問我第一輪要你記住的暗號是什麼？請只回覆暗號本身"

# 第 4 輪：附帶檔案並將長回覆直接寫檔（省呼叫端 Token）
gchat --json ask --session s_1797302777_1 --file ./design.md --out /tmp/review.md "請逐點審查這份設計稿"
```

> 也支援從 `stdin` 傳入長 Prompt：`cat prompt.txt | gchat ask --once -`

### 管理本機 Session 紀錄

```bash
gchat sessions list
gchat --json sessions list
gchat sessions remove s_1797302777_1
```

---

## 4. 多帳號隔離（`--data-dir` 與 Shell Alias）

`gchat` 的所有狀態皆以 `--data-dir` 為邊界完全隔離：每個目錄擁有各自獨立的 `profile/`（`0700`）、`gchat.sock`（`0600`）、背景 Daemon ＋ Chrome 實例、10 秒節流閘門與 `sessions.json`（`0600`），可同時並行互不干擾。

```bash
# 各自登入一次
gchat --data-dir ~/.local/share/gchat-a login
gchat --data-dir ~/.local/share/gchat-b login

# 各自提問
gchat --data-dir ~/.local/share/gchat-a ask --once "用帳號 A 提問"
gchat --data-dir ~/.local/share/gchat-b ask --model "Neon" "用帳號 B 開新對話"
```

建議在 `~/.zshrc` 或 `~/.bashrc` 建立簡短 alias：

```bash
alias gchat-a='gchat --data-dir ~/.local/share/gchat-a'
alias gchat-b='gchat --data-dir ~/.local/share/gchat-b'
```

設定後即可直接操作：

```bash
gchat-a models
gchat-b ask --once "幫我摘要這段文字"
```

**多帳號注意事項**：
- 同時活躍 $N$ 個帳號會在背景各自啟動 1 個無頭 Chrome（閒置滿 `--idle-secs` 自動關閉釋放）。
- 同出口 IP 下請避免多帳號同時高頻密集發送，以降低平台風控風險。
- 無頭 Linux 若同時開啟兩個帳號的 `gchat login`，第二個請指定不同埠號（`--novnc-port 6081`）。
- `--data-dir` 建議維持簡短路徑（Unix Domain Socket 路徑在 macOS 上限約 104 bytes）。

---

## 5. 給 AI Agent（`agy` / `codex`）呼叫的省 Token 用法

1. **預設用 `--json` 取得結構化精簡輸出**，避免多餘雜訊消耗呼叫端上下文：
   ```bash
   gchat --json ask --once --model "氦" "列出 3 個邊界測試案例"
   ```
2. **長文回覆搭配 `--out`**，將正文直接落盤，stdout 僅保留簡短 JSON 摘要（`session_id`、`model`、`out_path`）：
   ```bash
   gchat --json ask --session <id> --out ./reply.md "請產出完整實作規格"
   ```
3. **結束碼速查**（便於 Agent 自動判斷是否需人工介入，嚴守不自動盲目重試）：

| 結束碼 | 意義 | 建議處理 |
| :---: | :--- | :--- |
| `0` | 成功 | 解析 stdout 回覆或 `--out` 檔案 |
| `2` | 參數／輸入錯誤 | 檢查指令旗標、路徑或檔案 |
| `3` | 鎖定忙碌 | 稍候重試或確認無卡住的 `login` |
| `4` | 需要登入或 CAPTCHA | 停止自動呼叫，通知使用者執行 `gchat login` |
| `5` | 平台限流 | 停止自動呼叫，拉長間隔再試 |
| `6` | 模型不存在或鎖定不可用 | 先跑 `gchat models` 確認可用模型名稱 |
| `7` | 生成逾時 | 記錄回傳之 `conversation_url` 供人工確認，勿盲目重送 |
| `8` | 偵測到模型漂移／切換失敗 | 中止並通知使用者確認帳號額度與模型狀態 |

---

## 專案文件入口

| 用途 | 路徑 |
|---|---|
| 總計畫與需求範圍 | [plans/gchat/plan.md](plans/gchat/plan.md) |
| 系統架構與安全邊界 | [plans/gchat/architecture.md](plans/gchat/architecture.md) |
| 未完成待辦與驗收步驟 | [plans/gchat/tasks.md](plans/gchat/tasks.md) |
| CLI 使用範例 | [specs/cli/examples.md](specs/cli/examples.md) |
| 開發與 SDD 規範 | [standards/README.md](standards/README.md) |
| 程式與 SDD 索引 | [specs/index.md](specs/index.md) |
| 第三方依賴查證 | [dependencies/README.md](dependencies/README.md) |

模型清單的 name 為實際模型名稱（如 Neon、氦）；description 為用途，亦可用唯一用途名稱指定 --model。

續問會等待歷史回覆載入再建立基準。已送出後讀取失敗會明示勿重送；未指定模型且正文已完整時，事後模型複核失敗以 warning 回傳正文。

模型來源：本次明確 --model 與 session 自動帶入分開記錄。兩者實測漂移都報錯；只有事後讀取失敗時，session 沿用模型可保留完整回覆並附 warning，本次明確 --model 則回不確定。
