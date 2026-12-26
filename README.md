# cookie-sync

基于 [`rookie-cookies`](https://github.com/teng-lin/rookie-cookies)（v0.6）的轻量 Rust 单二进制工具，从本地浏览器（Chrome / Arc / Brave / Edge / Firefox / Safari 等）按域名精准提取 Cookie，并转换为标准 Playwright `StorageState` JSON，一键注入到 **`agent-browser`**、**`playwright-cli`** 或导出为 `0600` 权限的状态文件。

## 特性

- **零运行时依赖**：编译后为单个原生二进制，不依赖 Node.js / Python / jq。
- **双端兼容同一 Schema**：已针对 `agent-browser 0.45.1` 与 `playwright-cli 0.1.27` 实测对齐：
  - Session Cookie 的 `expires` 统一映射为 `-1`（避免被 Chromium 当作过期丢弃）；
  - 省略非标准 `session` 字段；
  - 原样保留 `domain` 前导点 / host-only 语义，不破坏 `__Host-*` Cookie；
  - `SameSite=None` 仅在 `secure=true` 时输出；
  - 默认通过 `DetailedCookie` 过滤 CHIPS 分区与 Firefox 容器隔离 Cookie。
- **安全默认**：不经命令行 `argv` 传递 Cookie 值；临时文件以 `0600` 权限创建并在 `state load` / `state-load` 完成后立刻删除。

## 构建与安装

需要 Rust ≥ 1.88（推荐通过 [rustup](https://rustup.rs/) 安装，无需 Homebrew LLVM）：

```bash
# 运行单元测试
cargo test

# 编译并安装到 ~/.cargo/bin/cookie-sync
cargo install --path .
```

## 常用示例

### 1. 查看本地浏览器 Profile（不触发钥匙串）

```bash
cookie-sync --browser chrome --list-profiles
```

### 2. 脱敏干跑检查域名匹配（不输出 Cookie 值）

```bash
cookie-sync --browser chrome --profile Default -d github.com --dry-run
```

### 3. 注入 `agent-browser`（默认目标）

```bash
cookie-sync \
  --target agent-browser \
  --browser chrome --profile Default \
  -d github.com -d githubusercontent.com \
  --session gh-work --persist \
  --url https://github.com

# 后续直接复用持久化会话（无需重复读取 Chrome）
agent-browser --session gh-work --restore open https://github.com/notifications
```

> 仅传 `--url` 不传 `-d` 时，会自动从 `--url` 提取主机名作为匹配域名（并自动包含父域 `.example.com` 的共享 Cookie）。

### 4. 注入 `playwright-cli`

```bash
cookie-sync \
  --target playwright-cli \
  --browser chrome --profile Default \
  -d github.com -d githubusercontent.com \
  --session gh-work --persist \
  --url https://github.com

# 后续在会话内操作
playwright-cli -s=gh-work snapshot
```

### 5. 仅导出标准 `storageState.json`（权限 `0600`）

```bash
cookie-sync --target file --out ./gh-state.json -d github.com
```

## 发布与分发（GitHub Releases + Homebrew Tap）

仓库已内置发布配置：

- [`.github/workflows/release.yml`](.github/workflows/release.yml)：推送 `v*` tag 时自动构建 macOS（Apple Silicon / Intel）与 Linux 压缩包，生成 `SHA256SUMS.txt` 与 `cookie-sync.rb`，并发布到 GitHub Releases。
- [`install.sh`](install.sh)：一键下载、校验 SHA256 并安装到 `~/.local/bin`（可通过 `INSTALL_DIR` / `COOKIE_SYNC_VERSION` 覆盖）。
- [`packaging/homebrew/cookie-sync.rb.tmpl`](packaging/homebrew/cookie-sync.rb.tmpl)：Homebrew Formula 模板。

### 首次配置

1. 将 [`install.sh`](install.sh) 中的 `__OWNER__/__REPO__` 替换为你的 GitHub 仓库名。
2. 打标签并推送即可触发发版：
   ```bash
   git tag v0.1.0
   git push origin v0.1.0
   ```
3. （可选，启用 Homebrew Tap 自动更新）新建公开仓库 `<owner>/homebrew-tap`，并在本仓库 Secrets 中添加具备该 Tap 仓库 `contents: write` 权限的 PAT，命名为 `HOMEBREW_TAP_TOKEN`。之后每次发版都会自动推送 `Formula/cookie-sync.rb`。

### 用户安装方式

```bash
# 方式一：一键脚本（macOS / Linux）
curl -fsSL https://raw.githubusercontent.com/<owner>/<repo>/main/install.sh | sh

# 方式二：Homebrew Tap（推荐 macOS 用户）
brew install <owner>/tap/cookie-sync
brew upgrade cookie-sync
```
