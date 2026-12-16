# Windows 验收

## 切换前

确认安装版或解压后的程序在同一个目录。首次使用时保持暂停，先退出旧版守护，再使用自己的教学区账号进行联网验证。测试中如需回退，先关闭新版自启并从托盘退出全部，再启动旧版。

## 现场验收

| 场景 | 预期结果 |
| --- | --- |
| 已正常联网时开启守护 | 检测为在线，认证次数不增加 |
| 教学区需要认证 | 匹配校园认证页才提交，复检外网成功后才显示在线 |
| 拔线、断开 Wi-Fi、切换热点或 VPN | 丢弃旧任务，缺少有效校园网证据时不提交账号 |
| 睡眠 10 分钟再唤醒 | 等待网络稳定后复检，休眠期间无在线时长累积 |
| 暂停后切换网络 | 保持暂停，不自动恢复认证 |
| 退出全部 | 桌面端和后台进程均退出，等待一分钟无复活 |
| 账号被拒绝 | 停止认证，更新凭据才可重新尝试。用离线测试覆盖，避免真实账号被锁定 |

## 七天采样

在程序目录打开 PowerShell 7，保持窗口运行。采样不启动后台，不提交账号。默认每分钟记录一次状态、进程号、内存、CPU 累计秒数和句柄数，写入本地 CSV。可按 Ctrl+C 提前结束。安装目录不可写时请指定可写的报告路径。

~~~powershell
./measure-guardian.ps1 -Directory . -Report "$HOME/guardian-week.csv"
~~~

检查进程号变化、持续增长的内存和句柄数、服务不可用时段、采样时间缺口。采样间隔内的短暂异常可能漏记，需结合活动记录和现场情况核对。CSV 不包含账号、密码、网络标识或原始状态 JSON，分享前请检查时间和运行状态是否可公开。

## 仅限测试环境

仓库中的 test-recovery.ps1 需要未配置新版的独立 Windows 用户环境。它启动测试桌面端，强制终止该目录的测试后台并核对恢复后的暂停状态和单实例，最后关闭测试程序。请勿在日常使用的账号上执行。安装和卸载流程由 Windows CI 临时环境单独验证。

## 打包

在仓库根目录按桌面端构建指南完成 Windows x64 的 NSIS 构建后，用 PowerShell 7 执行 `./packaging/windows/package.ps1 -OutputDirectory windows-release`。输出目录必须尚不存在。脚本核对 CLI 版本，从明确的文件列表生成便携版，逐项读取压缩包校验 SHA-256，再输出安装包和 SHA256SUMS。校验值仅用于比对文件，不代表发行者签名。

## 更新与回滚

默认关闭自动检查。开启后桌面端会在启动及运行期间检查上次成功查询时间，超过 24 小时才再次查询，失败后每小时重试。发现新版本时「关于」旁显示圆点。点击「检查更新」可立即刷新。确认升级会结束桌面端和后台，未保存的会话密码会丢失。

只支持安装版 Windows x64。程序从同一项目的 v<版本> 发行页下载安装包和分离签名，验证当前和目标版本后才启动 NSIS。首次升级也需要当前版本的签名资产已经公开。没有发布的本地预览包可通过手动运行安装包切换，无需上传任何凭据。

「关于」中的回滚只切换程序版本，不还原用户配置、凭据或数据库。上个版本的安装包和签名位于 %LOCALAPPDATA%\org.szu-net.guardian\updates。若新版本无法启动，可使用可信旧版安装包手动恢复。回退前退出两个进程并备份 %APPDATA%\szu-net。跨数据库格式的降级必须先验证兼容性。

## 维护者签名

每次签名前核对源码提交、安装包版本和 SHA-256。使用首次建立密钥的同一 Windows 用户，在仓库根目录运行 PowerShell 7。

~~~powershell
./packaging/windows/sign-update.ps1 -Installer ./windows-release/SZU-Guardian-2.0.0-alpha.4-windows-x64-setup.exe
$env:GUARDIAN_SIGNED_TEST_DIR = (Resolve-Path ./windows-release).Path
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml verify_local_package_if_supplied -- --ignored
~~~

安装包和同名 .sig 必须一起上传到对应版本的发行草稿。CI 不持有私钥，不会自动发布。原始签名为 P-256 SHA-256 固定长度格式，覆盖平台、版本和安装包摘要。验签公钥随客户端编译。私钥由 Windows 当前用户 DPAPI 保护，位于 %LOCALAPPDATA%\SZU-Guardian-Signing\update-v1.dpapi。不要提交私钥。此签名仅用于应用更新校验，不提供 Windows Authenticode 身份认证。
