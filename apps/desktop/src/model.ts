import type { Quality } from "./quality";
import { invoke } from "@tauri-apps/api/core";
export type Config = {
  zone: string;
  interval: number;
  timeout: number;
  auth_timeout: number;
  auto_guard: boolean;
  dorm_network: string | null;
};
export type Snapshot = {
  diagnostics?: Partial<
    Record<
      | "via_tunnel"
      | "tunnel"
      | "physical"
      | "proxy"
      | "fake"
      | "system_dns"
      | "adapter_dns"
      | "campus_fallback"
      | "recent"
      | "internet"
      | "access"
      | "default_route",
      boolean
    >
  > & {
    session?: string;
    campus_path?: string;
    primary?: string;
    secondary?: string;
    retry?: string;
  };
  trusted_count?: number;
  trusted?: boolean;
  state: string;
  zone: string;
  configured: boolean;
  active: boolean;
  remember: boolean;
  has_secret: boolean;
  username: string;
  network_id: string | null;
  detail: string;
  auth_retry_at?: number | null;
  last_check: number | null;
  next_check: number | null;
  online_since: number | null;
  latency_ms: number | null;
  config: Config;
  version: string;
};
export type Entry = Pick<Snapshot, "state" | "detail"> & { ts: number };
type Sample = {
  online_secs: number;
  known_secs: number;
  uncertain_secs?: number;
  attempts: number;
  outages: number;
};
export type Stats = Sample & {
  unknown_secs: number;
  faults?: Record<string, number>;
  avg_recovery_secs: number | null;
  daily: (Sample & {
    day: string;
    unknown_secs?: number;
    latency?: Quality["latency"];
  })[];
  quality?: Quality;
};
export type Request = { op: string; [key: string]: unknown };
export const rpc = <T>(request: Request) => invoke<T>("request", { request });
export const states: Record<string, string[]> = {
  Initializing: ["初始化中", "Initializing"],
  NoNetwork: ["无网络连接", "No network"],
  Checking: ["正在检测", "Checking"],
  Online: ["网络在线", "Online"],
  Degraded: ["连接不稳定", "Degraded"],
  DnsFailure: ["DNS 异常", "DNS failure"],
  AuthRequired: ["需要认证", "Sign-in required"],
  Authenticating: ["正在认证", "Signing in"],
  Verifying: ["验证连接中", "Verifying"],
  Backoff: ["等待重试", "Retry scheduled"],
  CredentialsInvalid: ["凭据无效", "Invalid credentials"],
  OutsideCampus: ["未确认校园网", "Campus network unconfirmed"],
  Paused: ["守护已暂停", "Paused"],
};
export const zones: Record<string, string[]> = {
  auto: ["自动识别", "Automatic"],
  teaching: ["教学区", "Teaching"],
  dorm: ["宿舍区", "Dormitory"],
};
export const monitored = (s: Sample) => s.known_secs + (s.uncertain_secs ?? 0);
export function fraction(part: number, total: number) {
  if (!total) return "—";
  const rounded = +((100 * part) / total).toFixed(1);
  if (rounded === 100 && part < total) return ">99.9%";
  if (rounded === 0 && part > 0) return "<0.1%";
  return rounded + "%";
}
export const percentage = (s: Sample) => fraction(s.online_secs, monitored(s));
export function duration(seconds: number | null) {
  if (seconds === null) return "—";
  const n = Math.max(0, Math.round(seconds));
  return n >= 3600
    ? Math.floor(n / 3600) + " h " + Math.floor((n % 3600) / 60) + " min"
    : n >= 60
      ? Math.floor(n / 60) + " min " + (n % 60) + " s"
      : n + " s";
}
export const time = (ts: number | null, date = false) =>
  ts ? new Date(ts * 1000).toLocaleString("sv-SE").slice(date ? 5 : 11) : "—";
export function notifyState(prev: string | undefined, state: string) {
  return (
    !!prev &&
    prev !== state &&
    [
      "Online",
      "CredentialsInvalid",
      "NoNetwork",
      "DnsFailure",
      "Backoff",
    ].includes(state)
  );
}
export function localRange(from: string, to: string) {
  const start = new Date(from + "T00:00:00").getTime() / 1000,
    end = new Date(to + "T23:59:59").getTime() / 1000;
  return start <= end && end - start < 90 * 86400 + 3600
    ? { from: start, to: end }
    : null;
}
export type T = (zh: string, en: string) => string;
const translations: Record<string, string> = {
  "Login accepted, verifying connectivity": "认证已接受，正在复检外网",
  "Waiting for network to settle": "网络发生变化，等待连接稳定",
  "Cannot persist authentication guard":
    "无法保存认证保护状态，已阻止登录，请检查磁盘空间",
  Starting: "正在启动",
  "History recovered; monitoring stopped":
    "已保留损坏的记录，并新建了活动数据库。请核对账号后再恢复守护。",
  "Monitoring paused": "已暂停自动检测",
  "Checking connectivity": "正在检测网络连接",
  "IPv4 Srun portal verified over campus HTTPS":
    "已通过学校 HTTPS 站点核实深澜 IPv4 认证入口和本机地址",
  "IPv4 Srun redirect detected but not verified":
    "检测到深澜 IPv4 认证页，尚未通过学校站点核验。守护会自动复查，请勿在陌生页面输入密码。",
  "Teaching session offline and physical address verified":
    "教学区已离线，已核对物理网卡地址",
  "Campus session response has conflicting status fields":
    "学校返回的会话状态相互矛盾，已暂停认证",
  "Campus session offline but portal verification failed":
    "学校报告已离线，认证页的接入点或本机地址暂未核实，将自动重试",
  "Campus session address or zone mismatch":
    "校园网会话与本机地址或区域不符，已阻止认证",
  "External DNS lookup failed but a recent address passed a live Internet check":
    "外网域名解析异常，已用近期地址实时验证外网可达",
  "Virtual DNS answer filtered, campus HTTPS and Internet verified":
    "已过滤虚拟地址，学校 HTTPS 会话和外网均正常",
  "Campus connection timed out, fallback HTTPS and Internet verified":
    "学校站点连接超时，已通过备用地址确认认证和外网正常",
  "Campus connection failed, fallback HTTPS and Internet verified":
    "学校站点连接失败，已通过备用地址确认认证和外网正常",
  "Campus DNS unavailable, fallback HTTPS and Internet verified":
    "学校域名解析失败，已通过备用地址确认认证和外网正常",
  "Campus session and backup Internet response verified":
    "教学区已认证，备用外网探测正常",
  "Backup Internet response verified, campus session unknown":
    "备用外网探测正常，校园网认证状态待确认",
  "Virtual DNS answer filtered, campus session unavailable":
    "已过滤虚拟地址，暂时无法核实校园网认证状态",
  "Campus connection timed out": "学校站点连接超时",
  "Campus connection failed": "学校站点连接失败",
  "Campus session verified, Internet reachable via tunnel":
    "教学区已认证，外网经 VPN 隧道可达",
  "Teaching session and Internet verified": "教学区已认证，互联网可达",
  "Campus session query limited; login paused":
    "学校限制了会话查询，暂停登录，两分钟后可重查",
  "Teaching session active but Internet probe failed":
    "教学区已认证，但外网检测失败",
  "Teaching session active but Internet probe failed (both DNS lookups failed)":
    "教学区已认证，主备外网域名均未解析成功",
  "Teaching session active but Internet probe failed (timeout)":
    "教学区已认证，外网探测超时",
  "Teaching session active but Internet probe failed (transport)":
    "教学区已认证，外网请求连接失败",
  "Teaching status unavailable and redirect unrecognized":
    "无法查询教学区认证状态，且未识别到校园网登录页",
  "Conflicting campus zones": "教学区和宿舍区信号冲突，已暂停本次认证",
  "Fake-IP filtered and DNS unavailable":
    "已过滤代理虚拟地址，未能解析真实地址",
  "Portal or route recheck failed": "登录前复查未通过，请检查接入点和网卡",
  "Challenge rejected or address mismatch":
    "认证服务器未确认本机地址，已取消登录",
  "Diagnostic only; no sign-in": "仅诊断，未提交账号",
  "Teaching network not trusted": "当前网络不在教学区可信列表中",
  "Dorm approval required": "需要先授权当前宿舍网络",
  "Verify this teaching network first": "请先运行诊断，确认当前教学区网络",
  "Trusted network list full": "可信网络已达 32 个",
  "Internet reachable": "可访问互联网",
  "Campus login required": "需要登录校园网",
  "Tunnel is the default route and no unique physical adapter was found":
    "默认路由走隧道，未找到唯一可用的物理网卡",
  "Connectivity probe timed out": "网络检测超时",
  "Probe redirects did not confirm the configured campus zone":
    "重定向未能确认配置的校园网区域",
  "Campus portal detected but its network route could not be verified":
    "已发现校园网认证页，但无法验证网卡路由",
  "Internet reachable through the physical adapter with system DNS":
    "使用系统 DNS 解析后，已通过物理网卡确认联网",
  "Internet reachable through the physical adapter":
    "已通过物理网卡确认互联网可达",
  "Campus network not confirmed": "未确认当前为校园网",
  "Physical and system DNS could not resolve a connectivity probe":
    "物理网卡与系统 DNS 均未能解析检测地址，请检查 VPN 的 DNS 设置",
  "DNS lookup failed": "域名解析失败",
  "No usable route": "没有可用的网络路由",
  "Probe results inconclusive": "检测结果不一致",
  "Retry cooling down": "稍后自动重试",
  "Update account credentials": "请更新账号或密码",
  Waiting: "等待下一次检测",
  "Campus authentication": "正在提交校园网认证",
  "Settings saved": "设置已保存",
  "Check in progress": "检测正在进行中",
  "Set up your account first": "请先设置校园网账号",
  "Credential store failed": "无法访问系统凭据库",
  "History unavailable": "活动记录读取失败",
  "Guardian unavailable": "后台服务不可用",
  "Guardian timed out": "后台服务响应超时",
  "Cannot update autostart": "无法修改开机启动设置",
  "Cannot write report": "无法写入报告",
  "Confirm consent on the current network": "网络已变化，请重新确认授权",
  "OS credential store unavailable":
    "系统凭据库不可用，请检查 Windows 凭据管理器",
  "Invalid password": "密码为空、过长或含有换行符",
  "Enter password for new account": "更改账号时需要输入对应密码",
  "Missing password": "请输入密码",
  "Invalid zone, account, consent or timing": "请检查账号、网络区域和时间参数",
  "Cannot save preferences": "无法写入偏好设置，请检查文件权限",
  "Cannot stage config": "无法创建临时设置文件，请检查目录权限",
  "Cannot save config": "无法保存设置，请检查磁盘空间",
  "Cannot replace config": "无法替换配置文件，请检查文件是否被占用",
  "Choose a local .env file up to 64 KiB":
    "请选择不超过 64 KiB 的本地 .env 文件",
  "Cannot open legacy configuration": "无法打开旧版配置，请检查文件权限",
  "Invalid legacy configuration": "旧版配置格式有误，请检查 .env 文件",
  "Invalid legacy interval": "旧版配置的时间参数格式有误",
  "Incomplete legacy account": "旧版配置缺少账号或密码",
};
export function translate(t: T, detail: string) {
  return t(translations[detail] ?? detail, detail);
}
