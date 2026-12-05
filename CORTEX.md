# CORTEX.md — CAN Translate 工程执行规范

本文件约束所有在 `CAN-TRANSLATION` 仓库中协作的工程师与 AI Agent。

## 1. 核心铁律

1. **先检查，后修改**：动手前检查 Git 状态、现有 Crate 边界与本机环境，绝不盲目重建或覆盖已有改动。
2. **绝不伪造测试结果**：编译通过不等于功能通过。所有验收结论必须基于真实运行输出；缺少平台或模型时必须诚实标明未验证项。
3. **分阶段门禁交付**：严格按 `M0 → M1 → M2 → M3 → M4 → M5 → M6` 推进；前一阶段验收未通过前，不得堆叠后续功能。
4. **核心独立于 UI**：`can-translate-core` 和 `can-translate-providers` 严禁依赖 `tauri` 或任何 GUI 框架。
5. **Local-first 与隐私红线**：
   - 本地模型不可用时只返回清晰错误与引导，绝不静默切换云端上传文本。
   - API Key 严禁写入 SQLite、普通 JSON 配置文件或日志，必须使用操作系统凭据管理。
   - 日志严禁记录完整翻译正文。

## 2. CAN 系列接口一致性规范（对齐 `CAN PDF`）

姐妹项目位于 `E:\AI CODING\CAN PDF`。本仓库保持以下统一约定，便于未来 CAN PDF / CAN Word 直接调用：

- **应用标识**：`app.can.translate`（对齐 `app.can.pdf`）。
- **双二进制形态**：桌面应用 `can-translate` + 命令行与 MCP 工具 `cantranslate`（对齐 `can-pdf` + `canpdf`）。
- **CLI 输出契约**：支持全局 `--json`，返回统一信封：
  ```json
  { "ok": true, "command": "<name>", "data": {}, "error": null }
  ```
- **MCP 协议契约**：JSON-RPC 2.0 over stdio，协议版本 `2024-11-05`，工具参数采用 `camelCase`，输出采用 `{ content: [{ type: "text", text }], isError }`。
- **桌面窗口命令与视觉 Tokens**：复用 `app_minimize` / `app_toggle_maximize` / `app_close`、无边框 `decorations: false`、CANS 浅灰深绿静默色板（`#ededeb` / `#fdfdfc` / `#252724` / `#767b76` / `#3f4843` / `#e5e8e4` / `#dedfda`）。

## 3. 代码风格约束

- 保留既有功能、降低嵌套层级、优先清晰度而非炫技单行写法、收敛重复逻辑。
- 新增依赖必须在 `LICENSES.md` 中登记用途、版本、许可证与可替换性。
- Windows PowerShell 本地开发注意：如系统默认 `PATH` 未包含 `%USERPROFILE%\.cargo\bin`，需在命令前追加该路径。
