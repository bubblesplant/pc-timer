# 贴图与拼图实现契约

适用范围见[需求稿](./pin-collage-requirements.md)。命令沿用 `toolboxRequest`，有参数时封装为 `{ request }`。结构字段使用 camelCase，报错复用 `CommandError`。

## 拼图窗口与素材

- 工作台只有一个，Tauri 窗口标签为 `collage`，入口为 `/?window=collage`。`collage_open` 由主窗调用。托盘复用原生 `image_tools::collage::open(&AppHandle)`。工作台确认关闭后调用 `collage_close({ discardDraft })`，丢弃时保留并行新加入的待接纳素材。
- `collage_add_image({ image: ImageRef })` 由主窗或贴图自身调用，读取调用方持有的成图版本。截图遮罩调用 `capture_finish` 并传入 `destination: 'collage'`，同一次提交完成素材保存和结束截图。贴图管理页通过原生 `add_from_owner` 把某张贴图交给工作台。素材使用独立像素和工作台读权限。关闭来源窗口或继续标注来源图片后，工作台仍保有加入时的画面。
- `collage_import({ kind: 'files', paths?: string[] })` 由工作台调用，省略 `paths` 时打开 Windows 多选对话框。`collage_import({ kind: 'clipboard' })` 读取剪贴板图像。同一批中逐项接纳，返回 `{ added: number, failed: { name: string, message: string }[] }`。取消文件对话框时 `added` 为 0 且 `failed` 为空。
- 工作台通过 `collage_get` 读取 `{ assets: CollageAsset[], pendingIds: string[], draft: CollageDraft | null }`。`CollageAsset` 为 `{ id: string, image: ImageRef, name: string, source: 'file' | 'clipboard' | 'capture' | 'pin', edgeColor: string | null }`。`edgeColor` 为可用于背景的 `#RRGGBB` 边缘色。预览和缩略图复用窗口权限下的 `readImageUrl`。原生添加素材后向 `collage` 发送 `toolbox-collage-changed`，工作台先订阅事件，再读取快照。
- `CollageDraft` 为 `{ assetIds: string[], state: object }`，其中 `assetIds` 为有序列表，`state` 保存当前布局、各图位置、尺寸、间距、留白、背景和对齐。`collage_save_draft({ draft: CollageDraft, acceptedIds: string[] })` 在持久化成功后确认已接纳的待加入素材。刷新时只合并尚未接收的 `pendingIds`，避免重复加入。恢复提示选择丢弃时调用 `collage_discard_draft({ keepPending: true })` 以保留此次打开携带的新图。
- 工作台以串行请求保存草稿。素材删除后仍可在当前窗口通过撤销恢复。草稿与必要素材保存在本机应用数据下。新工作台打开已有草稿时可选择恢复或丢弃。

## 拼图输出

- 界面根据布局生成成品像素尺寸与整数矩形，预览缩放只改变查看比例。`collage_output({ action, format, width, height, background, layers })` 只接受工作台调用。`action` 可取 `copyImage`、`saveImage` 或 `annotate`。`format` 可取 `png` 或 `jpeg`。`background` 为 `#RRGGBB` 或 `null`。`layers` 按从后到前的绘制顺序传入 `{ id: string, x: number, y: number, width: number, height: number }[]`。
- 原生根据同一几何合成并复核权限、整数矩形和成品上限。输出返回 `{ status: 'done' | 'cancelled' }`。复制使用 PNG 像素，保存对话框根据格式选择 PNG 或 JPEG，透明画布只使用 PNG。合成失败或取消保存时保留草稿。
- `annotate` 将成图存入主窗图片库，向主窗发送 `toolbox-collage-edit`，载荷为 `ImageRef`。主窗通过 `collage_edit_ack({ image })` 确认，再在「截图录屏」打开现有编辑器。收到确认后，工作台清理当前草稿并关闭。确认超时保留草稿。
- 「新建截图」和工作台内 `Alt+D` 复用 `capture_begin`，参数为 `{ target: { kind: 'region' }, delayMs: 0, includeCursor: false, purpose: 'collage' }`。选区确认后使用截图编辑器的「加入拼图」。截图编辑器或贴图按 `Alt+D` 时使用当前成图版本。

## 贴图与共享图片导入

- 旧的 `pin_create({ source: { kind: 'image', image } })` 保持有效。文件和剪贴板入口使用同一图片验证与解码。共享 Rust 模块为 `image_tools::picture_import`，公开给同层的 `choose_picture_paths(WindowId)`、`decode_picture(&Path)` 和 `clipboard_image(WindowId)`。返回 `Result` 并使用既有 `CommandError`。
- 贴图详情继续提供现有 `image`、`locked` 和识字字段。原生负责窗口缩放、焦点、置顶、显隐、穿透和工作区范围。变化事件为 `toolbox-pin-changed`。贴图新增命令清单及浮条窗口标签由贴图开发同步给公共注册端。
- 设置中注册「从剪贴板贴图」全局快捷键，动作 ID 为 `pinClipboard`。旧配置继续有效，未绑定时显示未设置。发生冲突时沿用现有行为和原绑定。
