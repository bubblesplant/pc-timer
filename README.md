# 时区浮标

Windows 桌面时钟。把你实际所在的时区固定下来，即使切换 Windows 系统时区，也能一眼看到当地时间。

## 使用

1. 首次打开时，点击 **设置真实时区**，选中你实际所在的地区，例如 **北京时间（北京、上海）**。未选择时，应用记住首次启动检测到的时区。
2. 在应用里点 **修改系统时区 → 应用到 Windows**，也可以到 Windows 设置中修改。应用会刷新下方的系统时间，上方的真实时间不变。
3. 点击 **覆盖原时钟**，在 Windows 原时钟那一格显示真实时区的大字时分。底色跟随任务栏，让旧数字不透出来，也不挡旁边的按钮。空间足够时显示尼克、朱迪、窗沿和小爱心；空间偏小或启用高对比度时，只显示时分。
4. 如果想保留 Windows 原时钟，选 **透明小钟（不覆盖）**。小钟会贴到任务栏外侧，背景完全透明。两种模式都可以双击时间数字展开设置（键盘聚焦后可按 Enter 或空格）。单击时间、点击头像或留白都不会展开。设置窗口不会置顶，真实时区和最后使用的窗口模式会保存在本机。

覆盖只改变画面，不会关闭或替换 Windows 时钟，也不改动任务栏设置。Windows 11 若把时钟和通知铃放在同一个按钮里，小钟只覆盖能够单独定位的时间、日期，不盖铃铛。如果无法安全覆盖，应用会保留或返回设置，并在底部显示原因；反馈时可附上该提示和 `winver` 的 Windows 版本。此时仍可选 **透明小钟（不覆盖）**。任务栏自动隐藏时不能贴靠；全屏时小钟暂时隐藏。

如果 Windows 开启了「自动设置时区」，它可能会覆盖手动选择。可通过 **打开 Windows 设置** 检查；受单位策略限制时请联系管理员。应用不需要联网，两块时钟都以电脑当前时间为准；修改系统日期或时间本身会影响两块时钟。

## 开发与打包

项目由 `pnpm create bubbles@latest . --template vp-vue-eslint-vapor` 初始化，使用 Vite+、Vue Vapor 和 Tauri 2。Windows 构建需要 Vite+ (`vp`)、Node.js、pnpm、Rust MSVC、Visual Studio C++ Build Tools 和 WebView2。

```powershell
pnpm install
pnpm tauri dev
pnpm tauri build
```

`pnpm tauri build` 生成的 NSIS 安装包在 `src-tauri/target/release/bundle/nsis/`。`pnpm dev` 可在浏览器预览时钟；修改系统时区和任务栏小钟模式只在桌面版可用。运行 `vp test run` 可检查时区换算与夏令时行为。

## GitHub 自动发布

推送到 `main`（`git push origin main`）就会触发发版。检查、测试和打包通过后，流水线会把 **Windows x64 安装包、免安装版和 SHA-256 校验文件**上传到 [Releases](https://github.com/bubblesplant/pc-timer/releases)。不需要手动建标签、上传文件或配置个人访问令牌。

每次自动发版都会创建带构建编号的标签（例如 `v0.3.9+build.42`），指向本次打包的提交。同一应用版本可以多次发版。要升级应用版本，先运行 `vp exec changeset` 记录改动，再运行 `vp run release:version`，生成 `CHANGELOG.md` 并同步前端、Tauri 和 Rust 版本。提交生成的变更并推送到 `main` 即可；不会向 npm 发布。

如果只想打包、不发版，在 [Actions](https://github.com/bubblesplant/pc-timer/actions) 的 **Windows build and release** 中点击 **Run workflow**，从运行详情页的 **Artifacts** 下载试用包。当前没有配置代码签名。
