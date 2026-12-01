# 泡泡工具箱 · 开发契约

**阶段 2 已确认，进入首批开发。** 产品范围沿用已确认的 [PRD](./PRD.md) A01–A29；主窗以选定的 **B｜云上手账** 为准。以下约定供前端、原生端和测试共用，分批交付不删减功能。本文不代表功能已实现，也不触发推送或发版。

## B 版界面与兼容性（A01、A02）

- 主窗左侧为狐兔 Logo、时区时钟、鼠标连点、截图录屏、贴图与拼图、翻译，设置固定在底部。右侧随页切换；截图录屏下分「截图标注／长截图／录屏／历史」。最近截图在画布下用胶片缩略图呈现，无记录时显示空态，不把设计图里的风景当用户截图。
- 奶白纸面 `#FFF9F3`、淡粉纸边 `#EEDCDE`、淡紫书签 `#EEDAF6`、墨紫文字 `#3F3047`、深紫主按钮 `#7544A6`，月光蓝留给选框与冷色点缀。云纹只在左侧留白，中文用系统界面字体。画布、书签与浮动工具条还原 B 稿，不把整张稿当界面背景。
- 主窗缩窄时折叠图标侧栏、胶片横滚，标注工具与样式换行，不隐藏文字和马赛克。现有 `388×460` 逻辑像素下仍可访问设置、复制、保存和取消；普通调窗不切换小钟模式。原生截图工具条贴选区下边，触及边缘时翻到上侧并限制在宿主显示器工作区。
- 保持 Tauri 2、Vite+、`createVaporApp` 与逐文件 `<script setup vapor lang="ts">`，按功能拆组件和组合式函数。保留 `com.pctimer.desktop`、`main`、安装升级标识、`pc-timer.home-zone`、`pc-timer.compact` 及既有 `auto-clicker.json`。新导航不接管小钟的透明、覆盖或展开逻辑，也不重置现有时区与连点设置。
- 连点状态订阅由主窗应用生命周期持有，不因切页停止；继续支持左／中／右键、间隔和托盘停止。只有显式展开或从托盘打开主窗设置才恢复主窗；录键、截图遮罩和系统对话框不触发自动展开。

## IPC、状态与素材

- 新接口使用 Tauri `invoke`，命令名 `snake_case`，请求字段与返回字段 `camelCase`；有参数的命令统一 `{ request: { ... } }`。表中 `{…} → T` 表示请求字段与成功返回，失败拒绝为 `CommandError { code, message, retryable }`，不回传路径、凭据或外部服务响应体。既有接口兼容原参数和字符串错误。
- 公共错误码：`INVALID_ARGUMENT`、`NOT_AVAILABLE`、`BUSY`、`STALE_REVISION`、`TARGET_LOST`、`DISPLAY_CHANGED`、`CANCELLED`、`LIMIT_EXCEEDED`、`PERMISSION_DENIED`、`IO_FAILED`。领域错误单列；正常空结果不是错误。
- `capabilities() → { captureModes, imageFormats, recordingFormats, ocrLanguages, disabledReasons, limits }`；能力按安装资源与 Windows 探测返回，不能用文件扩展名或平台名冒充支持。网页预览只用明确标记的本地样例，不执行原生操作。
- `ImageRef { assetId, revision, widthPx, heightPx }` 指向不可变像素版本。操作基于该版本，编辑返回新版本。`JobSnapshot { jobId, revision, state, progress, result, error }` 的状态为 `queued | running | succeeded | failed | cancelled`；`job_get { jobId }` 可重新取状态，`job_cancel { jobId }` 可重复调用；已完成写入不能靠取消撤回。
- `toolbox-job-changed` 只发送 `{ jobId, revision }`；结果（包括识别文字）必须由拥有任务的窗口通过 `job_get` 读取。`toolbox-capture-changed`、`toolbox-record-changed` 和 `toolbox-shortcuts-changed` 定向发送状态通知。所有通知使用对应 ID 和单调递增的 `revision`；重连主动查询，UI 忽略过期版本及已关闭页面的结果。事件不作为所有权凭证，不传原图、录屏或密钥。
- Rust 管理会话、任务、剪贴板、文件对话框与素材引用。IPC 按窗口角色和素材／会话所有权校验；不能传裸路径、窗口句柄、任意命令或到处开放文件访问。图片预览 `image_read { image, variant, maxEdgePx } → PNG 二进制`，只读已授权且有上限的内容。文件来自原生选取、明确的拖入、剪贴板或已授权的本地素材。缩略图、识别和编码在线程外执行，分配前检查尺寸、容量与并发上限。

## 截图、标注与识字

### 首批锁定（A03、A04、A06、A07、A11、A20）

| 命令                                | 请求 → 结果                                                                                                                                                                                      |
| ----------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `capture_begin`                     | `{ target, delayMs, includeCursor } → CaptureSnapshot`。首批 `target: { kind: 'region' }`，零延时、不带光标。                                                                                    |
| `capture_get`                       | `{ sessionId } → CaptureSnapshot`。状态为 `preparing`、`selecting`、`editing`、`finished`、`cancelled` 或 `failed`。                                                                             |
| `capture_read`                      | `{ sessionId, monitorId, maxEdgePx } → PNG 二进制`。遮罩仅可读取自身会话和绑定屏的冻结预览。                                                                                                     |
| `capture_update`                    | `{ sessionId, expectedRevision, topologyEpoch, selection } → CaptureSnapshot`。`selection` 首批为单个矩形；拖拽时本地预览，提交时核对版本。                                                      |
| `capture_commit`                    | `{ sessionId, expectedRevision } → CaptureSnapshot`。锁定选区，产出裁剪素材，进入编辑，不立即复制、留档或保存。                                                                                  |
| `capture_finish` / `capture_cancel` | `{ sessionId, expectedRevision, image } → CaptureSnapshot` / `{ sessionId } → CaptureSnapshot`。完成转交最终成图，取消放弃未提交素材，二者只产生一个终态。                                       |
| `image_edit`                        | `{ image, change } → ImageRef`。`change` 为 `apply`（带标注操作）、`undo` 或 `redo`；首批矩形、箭头、画笔、文字、马赛克，撤销重做。标注使用成图坐标及独立样式，底图不改写。                      |
| `image_output`                      | `{ image, action, options } → JobSnapshot`。首批 `copyImage` 或 `saveImage`，成图 PNG；另用 `pin_create` 贴图。成功结果 `{ action, format }`，取消保存为任务 `cancelled`。                       |
| `pin_create` / `pin_close`          | `{ source: { kind: 'image', image } } → { pinId, revision }` / `{ pinId } → { closed }`。首批静态贴图可独立置顶、移动、关闭，不置顶主窗。                                                        |
| `ocr_start`                         | `{ image, region, language } → JobSnapshot`；`region` 缺省为整图。完成结果为 `{ blocks: [{ id, text, words: [{ id, text, rect }] }] }`。`text_copy { text } → { status }` 只写入明确选择的文字。 |

`CaptureSnapshot` 含 `sessionId`、`revision`、`state`、`topologyEpoch`、`monitors`、`selection`、`image` 和 `error`；生成选区图像前 `image` 为空。Rust 创建遮罩时注入 `sessionId` 和 `monitorId`，再校验窗口绑定，不信任 URL 中的 ID。矩形用 `{ x, y, width, height }`，左上包含、右下不包含；桌面坐标使用允许为负的全局物理像素。每屏提供 `monitorId`、`boundsPx`、`workAreaPx`、`scaleFactor` 与实际预览尺寸，在本屏映射坐标，不用单一 DPR。OCR 和标注矩形以成图左上角为原点。

一次只允许一个交互选区。Rust 暂停小钟位置跟踪并记录可见性，以独立遮罩展示冻结画面；不复用 `main`，不调用 `set_compact_mode(null)` 取图。区域框选松手时直接更新并提交有效选区，就地编辑、识字和输出，不再要求二次确认；单击不提交，按 `Esc` 可取消。紧凑状态下用全局键不弹主窗。完成时先转交成图引用，再关闭遮罩；已展开的工作区通过 `capture_get` 和定向事件取回成图。取消、关闭、显示拓扑变化和取图异常都释放遮罩并恢复原窗口模式，不持久化临时状态，不强制聚焦。迟到的提交或事件不能重新打开会话。自有窗口暂时排除及受保护内容按系统能力处理，不依赖截图排除标志作保证，也不绕过保护。选区外暗化不进入成图，跨屏空隙可为透明。

`apply` 接受带 `kind` 的 `operation`，包括 `rectangle { bounds, stroke }`、`arrow { start, end, stroke }`、`pen { points, stroke }`、`text { position, text, color, fontSizePx }`、`mosaic { bounds, blockSizePx }` 和 `mosaicBrush { points, widthPx, blockSizePx }`。点用 `{ x, y }`，`stroke` 含 `color`、`widthPx`，颜色用 `#RRGGBBAA`。每次马赛克涂抹作为一次编辑，笔刷宽度和块大小互不影响。同一编辑链只允许针对当前修订写入，撤销、重做发布新修订，撤销后再 `apply` 清除重做分支；旧引用在持有期间仍可读。

工具条对同一个编辑版本执行「识字、贴到桌面、保存、复制图片」；后端写入 Windows PNG 图像剪贴板格式及 `CF_DIBV5` 兼容位图，不把文件路径当图片复制。标注预览、保存和贴图使用同一合成结果。复制、保存与贴图成功后可完成并退出编辑；取消保存保留当前编辑。保存经原生对话框确认路径，先写临时文件、校验后提交。取消在写入剪贴板或替换最终文件前有效，已成功的操作不撤回；失败不留下半成品。

现有 NSIS 不假设具备 [Windows.Media.Ocr 的包标识](https://learn.microsoft.com/en-us/uwp/api/windows.media.ocr)。首批以随安装包分发的 Tesseract 离线引擎及简中／英语资源为基线；锁定可再分发版本和许可证后引入，用户不必联网或自己安装依赖。少资源明确报不可用，不自动下载或转云。无文字返回 `blocks: []`；校对与原词框对照、选中高亮和复制在本机，新增或重写文本不伪造原位置。

### 完善选区、长图、贴图与拼图（A03–A15）

- **选区及标注：**同一 `capture_*` 扩展屏幕、窗口、控件、跨屏、预设、续取冻结帧、几何增减选区；窗口／控件引用是本地 `targetId`，丢失报告 `TARGET_LOST`，可手工框选。`image_edit` 扩展 PRD 全部标注和图像编辑，自动马赛克可复核，橡皮擦仅删除标注；智能擦除为独立图像操作。
- **导出与历史：**`image_output` 扩展复制文件、快速保存、打印、格式与画质预览、PDF 分页；`history_list/remove/clear { kind, ... }` 区分 `captureImage | captureRegion | pin`，分页返回 `items, nextCursor`。`history_restore { kind, entryId }` 恢复相应资源。历史分开设保留上限和关闭开关；删除图片不删区域，不释放被活跃贴图引用的素材。
- **长截图：**`longshot_begin { selection, axis, scrollMode, policy }` 创建 `longshotId`；`longshot_step/get/trim/finish/cancel` 校验同一会话及修订号。进度含已拼段数、有效尺寸和匹配状态，无法匹配不吞掉已有片段；目标失效停自动滚动。普通模式 `finish` 得到可编辑 `ImageRef`，超长模式只按条带保存、不分配整图缓存，拒绝复制、贴图和普通编辑。
- **贴图：**`pin_list/update/restore` 管理类型、选区、分组、批量操作与恢复；`PinSnapshot` 至少含 `pinId`、`revision`、`kind`、`groupId`、`bounds`、`opacity`、`locked`、`clickThrough`。鼠标穿透有管理入口可以解除；实时窗口源只在运行时维持，丢失时提示，不进普通历史。类型专属操作使用对应动作而不执行嵌入内容。
- **独立拼图：**`collage_render { items, layout, canvas } → ImageRef`；素材可来自本地、截图、贴图或剪贴板；布局 `horizontal | vertical | free`。排序、间距、背景及自由位置是本地图像操作，成品复用同一编辑与输出链路，不走滚动匹配。

## 录制、回放和导出（A16、A17、A18、A19）

- `record_start { target, fps, countdownMs, mode, sources, includeControls } → RecordSnapshot`；目标 `region | window | screen`，`sources` 分 `systemAudio`、`microphone`、`camera`，默认全关。`mode` 为 `normal | quick`；快速录制先在原生保存对话框确认 MP4 位置。反馈实际启用来源，丢失时提示而非静默宣称仍有音轨。
- `record_control { sessionId, action }` 支持暂停、继续、停止、重新录制、取消倒计时；`record_get { sessionId }`、`record_list_recoverable()`、`record_recover { recoveryId }` 返回状态或恢复项。单活录制按 `countdown → recording ↔ paused → finalizing → ready | saved` 转移，另有 `failed`、`recoverable`、`cancelled`。停止幂等，立即停止采集再收尾。停止入口一直可用，主窗切页不影响录制状态。
- `RecordSnapshot` 至少含 `sessionId`、`revision`、`state`、`elapsedMs`、`activeSources`、`tracks`、`recordingId` 与 `error`。系统音和麦克风为独立音轨，记录有效片段与时长。中断保留可校验分段，重启只提示恢复，不自动重新开设备；不可恢复明确显示原因。涉及设备、Windows 捕获能力与编解码组件均需探测，画中画、键鼠提示和边录边标由录制会话在本地合成。
- `record_preview { recordingId }` 提供仅绑定此录制的本地可定位预览；`record_export { recordingId, format, startMs, endMs, quality, audioMix } → JobSnapshot`。裁剪为 `[startMs, endMs)`，播放倍速只作用于预览。MP4 可带选中的实际音轨，GIF／WebP 无声；MP3 仅用裁剪范围内实际录到且选中的音轨，可按音量混合。无轨返回 `NO_AUDIO_TRACK`，不写静音占位。失败或取消保留可回放内容，输出校验后才提交。

## 翻译、结构化识别与凭据（A21–A26）

- `barcode_scan { image, region }` 返回 `{ symbology, text, rect }[]`，不自动打开识别出的链接。贴图划选、`speech_export { text, voice, format }` 与朗读独立于翻译，普通文字识别及复制完全离线。
- `service_profiles_get/set` 管理元数据；`service_secret_set/remove` 只写入或删除，读取最多返回 `configured`。翻译设置分「平台 API」（百度、Google Cloud）和「大模型」（OpenAI 兼容 `baseUrl` 与 `model`），分别校验服务配置与能力，文本支持不等于视觉支持。
- `translate_text { profileId, text, sourceLanguage, targetLanguage } → JobSnapshot`，成功结果 `{ translatedText, detectedLanguage }`。前端只提交用户主动点翻译／重译时显示的待译文字；OCR 有选区时只发所选内容，不发送原图、其余文字或音视频。失败保留原文，不静默转服务；回填、对照、校对和朗读是本地操作。
- `recognize_prepare { image, region, kind, profileId }` 冻结裁剪及服务版本，返回 `requestId`、本地预览、目的、服务来源和短期过期时间。`recognize_confirm { requestId }` 由原生确认后才启动任务，授权绑定窗口、裁剪内容、识别类型和目的地且只能用一次。修改范围、服务、超时或重试须重新确认；未确认或取消不上传，发送后取消不能撤回。`recognize_cancel` 使尚未确认的请求失效。
- 结构化结果 `kind` 为 `table`（行列数、单元格位置及跨度）、`formula`（LaTeX 表达式）、`document`（标题、段落、表格、公式和配图结构块）。编辑、选部分复制和表格／公式／文档各格式导出都复用已识别结果，不再次发送图像。
- 外部请求在 Rust 服务适配器内执行。凭据按 Windows 用户保存在系统凭据保管库，不回显、不进日志、内容历史或迁移；与服务来源绑定，切换地址不复用。不跟随跨源重定向，公网只用 HTTPS；如启用本机模型，HTTP 仅限显式指定的回环地址。普通 WebView 不获得通用网络或文件权限。

## 统一设置、快捷键与入口（A27、A28、A29）

- 设置分「快捷键、翻译与识别、外观与启动、剪贴板与保存、更新与代理、配置迁移」。首批快捷键覆盖截图、连点启停，新增热键默认未绑定；后续按同一动作目录开放长图、贴图、录屏、文字工具。保持现有连点默认键，不强行换成 `F8`。
- `shortcuts_get() → { revision, bindings, recording }`；`shortcut_capture_begin { actionId } → { captureId }`；`shortcut_capture_end { captureId }` 可重复调用。Windows 只在录键界面处于前台时启用短时原生按键观察，通过 `toolbox-shortcut-captured { captureId, chord }` 传可绑定的组合；不依赖 WebView 收到已注册热键，不临时注销旧键，不拦截其他应用按键或保存原始按键流。录键期间工具箱快捷动作不触发，失焦、隐藏、超时或退出全部释放。连点正在运行时不进录键，保留热键及托盘停止入口。
- `shortcut_set { actionId, chord, expectedRevision }` 统一注册及保存；既有 `configure_auto_clicker` 复用同一注册表和提交锁。规范化修饰键和值，允许裸 `F1`–`F11`（含 `F8`），不吞裸字母、数字或系统保留键。重复返回 `SHORTCUT_CONFLICT`，系统拒绝返回 `SHORTCUT_REGISTER_FAILED`。先验证并注册候选，再持久化、切换生效路由、注销旧键；提交前失败保留旧绑定，候选不触发。如提交后旧键清理失败，新绑定仍生效，旧键不再触发，快照附可见清理告警。不可区分系统保留与其他应用时，不猜冲突来源。
- 托盘、悬浮球、鼠标拖动、资源管理器、预设、受限 JavaScript 和命令行共用动作注册表，不授予脚本任意 IPC、文件或网络能力。忽略列表和全屏暂停按实际前台判定，不屏蔽停止录制或连点的托盘兜底。动作入口不会绕过联网识别确认或其他系统权限。
- `settings_get/update` 管版本与偏好，`settings_export/preview_import/apply_import` 只处理版本化白名单。导入先列可应用项与冲突，保留未涉及设置，热键照常校验。配置同步由用户显式启用，采用同一白名单及冲突预览；内容、音视频、区域及图片／贴图历史、密钥从不进入文件或同步载荷。

## 分批与验证

| 批次               | 交付                                                                           | 必验                                                                                                                                                          |
| ------------------ | ------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1 · 基础链路       | B 主窗及既有工具；框选、基础标注、复制／保存 PNG、静态贴图、离线识字、统一录键 | 浏览器验导航、窄窗、键盘焦点、空态与错误态；Windows 11 验真实桌面、边缘工具条、成图一致、真实剪贴板、贴图、断网 OCR、裸 F8 冲突回滚、旧配置和小钟不意外展开。 |
| 2 · 桌面与媒体     | 精细选区、导出与历史、长截图、各类贴图、拼图、录制和真实音轨导出               | 混合 DPI／多屏位置、滚动匹配与超长仅保存、历史独立、设备状态、暂停／恢复、实际音轨与无音轨、异常中断恢复。                                                    |
| 3 · 高级工具与配置 | 翻译、结构化识别、朗读、智能编辑、其余动作与同步                               | 模拟服务断言最小文字请求、结构化识别取消零上传、配置不携带内容／凭据，出错不改旧设置。                                                                        |

各批以 PRD 验收项逐条记录，通过了部分路径不能把整条标为完成。构建前检查 `vp check`、`vp test`、`vp run build` 和对应 Rust 检查；原生行为再用 Windows 11 和安装后的应用验证，不以浏览器模拟替代。

### 首批联调补充

- 遮罩入口 `/?window=capture&sessionId=…&monitorId=…`，显示器字段 `boundsPx`、`workAreaPx`、`previewWidthPx`、`previewHeightPx`；请求冻结预览时采用实际预览最长边（不超过 2560 像素）。取景坐标仍按 `boundsPx` 映射，不把预览分辨率当原始尺寸。`capture_begin` 可先返回 `preparing`；主窗用事件或 `capture_get` 取后续快照。
- 贴图入口 `/?window=pin&pinId=…`，`pin_get { pinId } → { pinId, revision, image }` 校验贴图窗口绑定。只授予该角色开始自身窗口拖动的权限。最小化或收起主窗不影响贴图；关闭主窗停止当次连点，通知区可用时保留全局快捷键，完全退出时关闭贴图。主窗在 `capture_finish` 后可读、编辑和输出继承的成图链。
- `image_read` 的 `variant` 为 `preview | thumbnail`，返回受限 PNG 二进制；WebView 用本地 `blob:` URL 显示，释放时注销。单张成图不得超过 2000 万像素，单边不得超过 16384 像素；`capabilities.limits` 通知上限。`ocrLanguages` 仅列实际可用的 `eng`、`chi_sim`、`eng+chi_sim`；`text_copy` 成功返回 `{ status: 'copied' }`。
- `image_release { image } → { released: boolean }` 仅主窗可用。胶片淘汰已不显示、也不在编辑的成图后，主窗按 `assetId` 放弃整条编辑链；不影响已启动任务或贴图的独立持有。重复释放返回 `false`，不得移除其他窗口仍持有的素材。
- 首批动作 ID 为 `captureRegion | toggleAutoClicker`。绑定项为 `{ actionId, chord, registered, warning }`，`recording` 为 `{ captureId, actionId }` 或 `null`；`shortcut_set` 返回与 `shortcuts_get` 一致的快照。截图可以 `chord: null` 解绑；连点保留一个全局启停键。
