# ReMagic Store

ReMagic Store 是 ReMagic 的内置系统应用，设备上显示为“应用商店”。它独立
版本、可以独立升级，但不能通过普通应用卸载入口删除。v1 商店只收录三个
第一方应用：MagicPaper、KOReader 与“文件传输”。`koreader-for-remagic` 和
`remagic-upload` 只作为内部软件包名，不会出现在设备的应用卡片、详情页或
安装进度中。

当前仓库交付可构建的 Store CLI、签名 CatalogV1、下载与校验器，以及状态/UI
模型。QTFB 显示和触摸由 ReMagic Home 负责；Store 只下载经过签名目录选中的
包，再通过 ReMagic control v2 请求特权安装事务，不直接调用 Vellum、systemd
或写系统目录。

## 快速检查

```sh
./scripts/check.sh
```

开发检查器也可验证外部目录：

```sh
cargo run -p remagic-store -- verify \
  catalog/catalog-v1.json \
  catalog/catalog-v1.sig.json \
  catalog/trusted-keys.json
```

Catalog 中的产物 URL、大小和散列必须与对应 GitHub Release 资产逐字节一致；正式
发布前会重新下载并验证这三项。

发布维护者可运行 `scripts/verify-release-artifacts.sh`，在签署并推送 Catalog 前验证
三个应用的 GitHub Release 资产确实存在且与目录完全一致。目录中的 API、版本和包名
应从最终 bundle manifest 生成，不能手工填写。

## 模块

- `remagic-store-core::catalog`：CatalogV1、第一方策略、artifact 与双设备目标。
- `remagic-store-core::signature`：对原始目录字节做 Ed25519 验证，并检查
  SHA-256、信任根、发布时间和过期时间。
- `remagic-store-core::compatibility`：按产品、精确 OS 构建号、ReMagic API
  和 artifact 做 fail-closed 过滤。
- `remagic-store-core::state`：未安装、已安装、需要配置、有更新、不兼容、
  失败以及五阶段安装进度。
- `remagic-store-core::ui`：几何无关的目录页、详情页和进度页文档，供
  Paper Pro 与 Paper Pro Move 的 ReMagic 渲染器消费。

## CatalogV1 契约

目录由三个文件组成：

1. `catalog-v1.json`：目录原文。
2. `catalog-v1.sig.json`：原文字节的 SHA-256 与 Ed25519 签名。
3. `trusted-keys.json`：编译进 ReMagic 的可信公钥集合；生产环境不能从目录
   下载或替换信任根。

签名覆盖 `catalog-v1.json` 的原始字节，验证器不会重新序列化 JSON。验证顺序
为：信任根 → 摘要 → Ed25519 → schema/第一方策略 → 有效期 → 兼容性。
ReMagic 还必须持久化最后接受的 revision，并通过 `verify_with_floor` 拒绝签名有效
但版本倒退的重放目录。

应用条目的关键字段：

- `supported_devices` 使用 `paper_pro` / `paper_pro_move`；对应设备代号分别是
  `ferrari` / `chiappa`。
- `supported_os` 是精确系统构建号数组；空数组表示继承 ReMagic 对当前稳定 OS
  的平台门槛。
- `required_remagic_api` 是整数，必须与应用 manifest 的同名字段一致。
- `artifacts` 只存在于 Catalog；应用 manifest 不复制下载 URL 或散列。
- `universal_aarch64` 优先于设备专用 artifact。目录验证确保每个声明支持的
  设备都能选到产物。
- 默认卸载策略为 `keep_data`，清除数据必须是独立的破坏性操作。

## ReMagic 集成边界

ReMagic 必须把 Store 注册为 `id=remagic-store`、`kind=system` 的内部应用，并在
卸载控制面拒绝它。Store 通过适配层完成以下流程：

1. ReMagic Home 使用共享 DeviceProfile 检测产品和 `IMG_VERSION`，将产品、OS
   与 ReMagic API 作为严格参数传给 Store。
2. Store 下载选中的 artifact，复核 Catalog 中的大小与 SHA-256，并暂存到
   Store 私有缓存目录。
3. 安装映射到 `ControlIntent::Install { bundle }`，更新映射到
   `ControlIntent::Upgrade { app_id, bundle: Some(bundle) }`；回滚和卸载继续使用
   ReMagic control v2。
4. `ControlEvent::PackageProgress` 的 phase 映射为 `checking`、`downloading`、
   `verifying`、`installing`、`validating`；未知阶段不得伪装成成功。
5. 安装完成后重新读取 `AppViewV2`。MagicPaper 未配置时显示“需要配置”，
   KOReader 与“文件传输”安装成功后显示“打开”。

核心库从不依据屏幕分辨率猜设备，也没有 Move 专属坐标。设备差异仅存在于
`DeviceContextV1` 和 ReMagic 的渲染适配器。

## 安全与发布要求

- 生产目录只允许 `publisher.id=remagic`，且 v1 必须恰好包含三个固定 app id。
- Artifact 必须使用 HTTPS、非零大小和小写 64 位 SHA-256。
- 目录过期、系统时间早于生效时间、OS/API 不兼容或缺少设备 artifact 时均禁止
  安装。
- 正式签名私钥必须离线保存；仓库只保存公钥。轮换时先随 ReMagic 发布新公钥，
  再用新 key id 签目录。
- ReMagic 负责事务安装、last-known-good 回滚、数据保留和权限执行，Store 只
  提交意图并展示权威状态。

## 发布边界

- 本仓库不实现第二套 QTFB/触摸适配器；显示入口位于 ReMagic Home。
- 设备写入、回滚、卸载和数据保留由 ReMagic package manager 完成。
- Catalog 中提交到公开分支的生产 URL 必须指向已经发布且散列一致的 Release
  资产；尚未上传资产时目录只能用于本地预发布验收。
- 手机配置页不属于 v1 安装旅程，MagicPaper 首次打开时在自己的界面完成配置。

任何扩展都不能在 Store 中以 root shell 命令绕过系统生命周期管理。
