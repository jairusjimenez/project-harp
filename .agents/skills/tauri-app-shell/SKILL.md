---
name: tauri-app-shell
description: Guidance for Tauri v2 shell plugin with secure command execution and open behavior.
license: Apache-2.0
---


## When to use this skill

**ALWAYS use this skill when the user mentions:**
- Executing commands or opening external links / 执行命令或打开外部链接
- Shell plugin permissions or security risks / Shell 插件权限或安全风险
- Command allowlists and argument control / 命令白名单与参数控制

**Trigger phrases include:**
- "shell", "allow-execute", "allow-open", "command execution"
- "shell", "执行命令", "打开链接", "白名单"

## How to use this skill

1. Identify command and open requirements with allowed targets
2. Configure capabilities for shell allow-execute and allow-open
3. Apply strict allowlist or regex constraints for arguments
4. Validate behavior across platforms and error handling

## Outputs

- Shell capability allowlist plan / Shell 权限白名单方案
- Safe execution and open policy / 安全执行与打开策略

## Scope

- Boundary: Shell plugin capability and usage patterns only
- Key points: High-risk plugin requires strict permission control

## References

- https://v2.tauri.app/llms.txt
- https://v2.tauri.app/plugin/shell/
- https://v2.tauri.app/zh-cn/plugin/shell/

## Keywords

tauri shell, command execution, allow-execute, allow-open, security

## 常见陷阱 (Gotchas)

1. **Sidecar Path Mismatch (`os error 3` on Windows)**: `bundle.externalBin` in `tauri.conf.json` (or `tauri.windows.conf.json`) uses the path relative to `src-tauri/` (e.g. `"binaries/ffmpeg"`), which Tauri flattens next to the compiled executable (`ffmpeg.exe`). In Rust, `app.shell().sidecar(...)` resolves relative to `current_exe().parent()`, so **always pass the bare binary name** (`app.shell().sidecar("ffmpeg")`), never `"binaries/ffmpeg"`.
2. **Rust-Side vs. Frontend-Side Capabilities**: Frontend JS calls via `@tauri-apps/plugin-shell` require `shell:allow-execute` / `shell:allow-sidecar` in `capabilities/default.json`; Rust-side `app.shell().sidecar(...)` does not require exposing shell permissions to the webview.
3. **Process Cleanup & Timeouts**: Always wrap sidecar execution in a timeout and terminate the process tree on cancellation/timeout so child processes do not leak on Windows.

## 使用流程

### Step 1: 环境准备
确保开发环境已安装必要的依赖和工具。

### Step 2: 配置初始化
根据项目需求进行基础配置。

### Step 3: 核心功能使用
按照示例代码实现核心功能。

### Step 4: 测试验证
运行测试确保功能正常。

### Step 5: 部署上线
完成开发后进行部署和监控。
