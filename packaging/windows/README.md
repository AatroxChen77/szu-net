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

## beta.10 进程恢复

桌面端启动时会额外运行一个同目录的 szu-net.exe 监护进程。它不注册系统服务或计划任务，不读取账号密码。意外的非零退出会在 2、10、30 秒后依次尝试恢复，连续运行 5 分钟后重置次数。桌面端继续负责恢复后台服务。恢复不解除暂停，不会恢复未保存的会话密码。退出全部、仅退出桌面端、应用内升级或回滚时会先撤销监护。手工运行安装程序或卸载前，请从托盘退出全部。

可从 %LOCALAPPDATA%\org.szu-net.guardian\lifecycle.log 查看时间戳、版本、进程号和退出记录。超过 256 KiB 后轮换一次。quit-all 表示用户退出全部，quit-desktop-only 表示只关闭桌面，upgrade 和 rollback 记录应用内更新。desktop-fault-code 表示收到常见故障退出码，desktop-unexpected 表示其他非零退出。仅凭退出码无法判定外部终止者。previous-session-unclosed 表示上次未记录正常退出。如果整个进程树被同时结束或系统关机，监护也会终止，需要用户再次启动或依靠已启用的登录自启。

自动认证获接受后 30 秒内，首次自动复检在线且物理网络标识匹配才计成功。路由变化不继承授权或在线时长。未监测时段按所选时间范围截取，显示最近十个至少五分钟的区间。较短空白也计入未监测总时长。

## 七天采样

在程序目录打开 PowerShell 7，保持窗口运行。采样不启动后台，不提交账号。默认每分钟记录一次状态、进程号、内存、CPU 累计秒数和句柄数，写入本地 CSV。可按 Ctrl+C 提前结束。安装目录不可写时请指定可写的报告路径。

~~~powershell
./measure-guardian.ps1 -Directory . -Report "$HOME/guardian-week.csv"
~~~

在便携包中使用以下命令比较同一进程连续采样的首尾私有内存均值及句柄数变化。每端最多取 60 个样本，短记录取样本数的四分之一，至少一条。私有内存随缓存增长不一定表示泄漏。桌面进程指标不含独立的 WebView2 子进程。

~~~powershell
./memory-trend.ps1 -Report "$HOME/guardian-week.csv" | Format-Table
~~~

检查进程号变化、持续增长的内存和句柄数、服务不可用时段、采样时间缺口。采样间隔内的短暂异常可能漏记，需结合活动记录和现场情况核对。CSV 不包含账号、密码、网络标识或原始状态 JSON，分享前请检查时间和运行状态是否可公开。

## 仅限测试环境

仓库中的 test-recovery.ps1 需要未配置新版的独立 Windows 用户环境。它启动测试桌面端，强制终止该目录的测试后台并核对恢复后的暂停状态和单实例，最后关闭测试程序。请勿在日常使用的账号上执行。安装和卸载流程由 Windows CI 临时环境单独验证。

## 打包

在仓库根目录按桌面端构建指南完成 Windows x64 的 NSIS 构建后，用 PowerShell 7 执行 `./packaging/windows/package.ps1 -OutputDirectory windows-release`。输出目录必须尚不存在。脚本核对 CLI 版本，从明确的文件列表生成便携版，逐项读取压缩包校验 SHA-256，再输出安装包和 SHA256SUMS。校验值仅用于比对文件，不代表发行者签名。

## 更新与回滚

预览版默认开启自动检查，保留已有的显式关闭设置。Windows 安装版可在概览页一键更新并重启。开启后桌面端会在启动及运行期间检查上次成功查询时间，超过 24 小时才再次查询，失败后每小时重试。发现新版本时「关于」旁显示圆点。点击「检查更新」可立即刷新。确认升级会结束桌面端和后台，未保存的会话密码会丢失。

从 beta.9 起，预览通道先读取项目公开的 /releases.atom，从最近的条目中按语义版本比较，只识别本仓库的版本链接。检查最多三个较新标签的 Windows 安装包与签名是否已经公开，跳过只有标签或上传不完整的版本。正式通道只读取 /releases/latest 的同仓库正式版目标。首选渠道失败时才查询 GitHub Releases REST API。客户端不需要 GitHub 账号或令牌。各查询来源分别遵守限流冷却，支持秒数形式的 Retry-After 与 X-RateLimit-Reset。若所有渠道失败，会报告失败，不会写入“已是最新版”。

同一进程 10 秒内复用成功检查结果。点击升级时，若目标与最近 5 分钟内后端查到的版本一致，则免去再次请求版本列表。重启、目标变化或超时后重新检查。前端缓存不能单独授权升级。订阅可能有延迟，且只包含最近的发行版。GitHub 站点和安装包下载服务仍需可达。

beta.8 及更早版本仍使用原来的查询方式。无法自动更新时，可从[项目发行页](https://github.com/AatroxChen77/szu-net/releases)手动下载目标版本的 Windows 安装包。无需修改 VPN 或提供 GitHub 凭据。

只支持安装版 Windows x64。程序从同一项目的 v<版本> 发行页下载安装包和分离签名，验证当前和目标版本后才启动 NSIS。首次升级也需要当前版本的签名资产已经公开。没有发布的本地预览包可通过手动运行安装包切换，无需上传任何凭据。

「关于」中的回滚只切换程序版本，不还原用户配置、凭据或数据库。上个版本的安装包和签名位于 %LOCALAPPDATA%\org.szu-net.guardian\updates。若新版本无法启动，可使用可信旧版安装包手动恢复。回退前退出两个进程并备份 %APPDATA%\szu-net。跨数据库格式的降级必须先验证兼容性。

## 匿名更新链路验收

在仓库根目录执行下列检查。第一项在测试实例中暂停 REST 并从实际公开订阅查找比 beta.7 更新的版本。第二项在临时目录下载并验证 beta.7 与 beta.8 安装包和签名，不执行安装。

~~~powershell
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --bin szu-net-desktop live_anonymous -- --ignored --nocapture
~~~

## 维护者签名

每次签名前核对源码提交、安装包版本和 SHA-256。使用首次建立密钥的同一 Windows 用户，在仓库根目录运行 PowerShell 7。

~~~powershell
./packaging/windows/sign-update.ps1 -Installer ./windows-release/SZU-Guardian-2.0.0-alpha.4-windows-x64-setup.exe
$env:GUARDIAN_SIGNED_TEST_DIR = (Resolve-Path ./windows-release).Path
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml verify_local_package_if_supplied -- --ignored
~~~

安装包和同名 .sig 必须一起上传到对应版本的发行草稿。CI 不持有私钥，不会自动发布。原始签名为 P-256 SHA-256 固定长度格式，覆盖平台、版本和安装包摘要。验签公钥随客户端编译。私钥由 Windows 当前用户 DPAPI 保护，位于 %LOCALAPPDATA%\SZU-Guardian-Signing\update-v1.dpapi。不要提交私钥。此签名仅用于应用更新校验，不提供 Windows Authenticode 身份认证。

## alpha.9 兼容性回归检查

以下链接固定到本次阅读的源码版本。右侧记录本项目的实现选择。

| 参考源码 | 本项目的处理 |
| --- | --- |
| [Georgeupup/szu-network-guardian](https://github.com/Georgeupup/szu-network-guardian/blob/da81f205249bb3f413db60c94a19476aa2b89ed7/szu_guardian/srun.py) | 用会话接口区分在线、离线、未知。保留本项目的 TLS 验证。 |
| [charles-webber/szu-network-monitor](https://github.com/charles-webber/szu-network-monitor/blob/48a1c9f8459a95123e63f46203d6a4e4ade99b98/src/SzuLoginHelper/srun/direct_route.go) | 接入点从门户发现。只提取数字编号和有效 IPv4，忽略外部跳转。 |
| [t0dy/SZU-NetSentinel](https://github.com/t0dy/SZU-NetSentinel/blob/12f588518f24412355b058f62f7c825a6e040091/szu_sentinel/direct_network.py) | 过滤 Fake-IP。所有改动限定在应用内，保留系统代理设置。 |
| [zhihebai/SZUConnect](https://github.com/zhihebai/SZUConnect/blob/e4efbf37ec1cb6d1900cc63739647fb77f570491/windows/SZUConnect/core/src/portal_wire.cpp) | 检查 challenge 返回状态是否冲突，核对客户端地址。 |
| [cherry8027/szu-connect](https://github.com/cherry8027/szu-connect/blob/37d9984ef33e1a77c3f08f2f91b4226292b54259/src/Portal.cs) | 兼容多个明确的未登录响应。未知状态不能单独触发登录。 |
| [Pigkeeper-F/szu-campus-auto-login](https://github.com/Pigkeeper-F/szu-campus-auto-login/blob/0cce329844de4f9f95cb2bb6366d30fa9597c71c/srun_protocol.py) | 兼容 challenge 的地址字段差异，仍要求与本机源地址一致。 |
| [Sleepstars/SZU-login](https://github.com/Sleepstars/SZU-login/blob/22ac4c924ef6b29db1426f752155b9776d36658a/pkg/srun/client.go) | 分离接入点参数和客户端地址，认证参数统一使用核验后的值。 |

在仓库根目录运行 `cargo test --workspace --locked`。回环测试只使用合成数据，覆盖过期、区域改变、挑战地址不一致和登录复查。手动验证需在已登录的教学区运行以下只读检查。

~~~powershell
cargo test --locked -p szu-network live_adapter_dns -- --ignored
cargo test --locked -p szu-network live_teaching_session -- --ignored
~~~

前者要求网卡的 DNS 服务器可达，后者覆盖教学区与自动模式。两项都不会主动注销或登录。若默认路由是虚拟网卡，打开网络诊断比较默认路由和直连结果。只看到系统 DNS 时检查物理网卡 DNS 是否可达。不要根据单次外网失败推断账号失效。
