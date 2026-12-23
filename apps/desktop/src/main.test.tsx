// @vitest-environment jsdom
import { vi, expect, it, afterEach } from "vitest";
import {
  cleanup,
  render,
  screen,
  fireEvent,
  waitFor,
} from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { Account } from "./settings";
import { About } from "./about";
import type { Snapshot } from "./model";
import { App } from "./main";
import { localRange, notifyState, percentage, fraction } from "./model";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));

const status = {
  active: true,
  remember: false,
  configured: true,
  zone: "auto",
  config: {
    zone: "auto",
    auto_guard: false,
    interval: 60,
    timeout: 5,
    auth_timeout: 10,
  },
  state: "Online",
  last_check: 42,
  next_check: 50,
  online_since: 1,
  latency_ms: 12,
  diagnostics: {
    fake: true,
    tunnel: true,
    session: "online",
    physical: true,
    campus_path: "virtual",
    campus_fallback: true,
  },
  username: "test",
  has_secret: true,
  network_id: "network",
};
function setup(s = status) {
  vi.mocked(invoke).mockImplementation(async (cmd, args: any) => {
    if (cmd === "preferences")
      return { startup: false, hidden: false, tray: true };
    if (args?.request?.op === "logs") return [];
    return s;
  });
  render(<App />);
}
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
  localStorage.clear();
});
it("renders a real failure without sample status", async () => {
  vi.mocked(invoke).mockRejectedValue("Unavailable");
  render(<App />);
  await screen.findByText("无法连接后台服务");
  expect(screen.queryByText("网络在线")).toBeNull();
});
it("does not conflate startup, hidden and automatic guard", async () => {
  setup();
  await screen.findByText("网络在线");
  fireEvent.click(screen.getByText("设置"));
  fireEvent.click(screen.getByRole("switch", { name: "自动守护校园网" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("request", {
      request: { op: "configure", config: { auto_guard: true } },
    }),
  );
  expect(invoke).not.toHaveBeenCalledWith("preferences", {
    changes: expect.objectContaining({ startup: true }),
  });
});
it("gates dorm consent and keeps passwords out of preferences", async () => {
  setup({ ...status, configured: false, username: "", has_secret: false });
  await screen.findByText("设置校园网守护");
  fireEvent.change(screen.getByLabelText("账号"), {
    target: { value: "student" },
  });
  fireEvent.change(screen.getByLabelText("密码"), {
    target: { value: "dummy-test-only" },
  });
  fireEvent.click(
    screen.getByRole("switch", { name: "允许当前网络的宿舍区认证" }),
  );
  await screen.findByText("确认信任当前网络？");
  fireEvent.click(screen.getByText("确认"));
  fireEvent.click(screen.getByText("保存设置"));
  expect(invoke).toHaveBeenCalledWith("request", {
    request: {
      op: "configure",
      username: "student",
      password: "dummy-test-only",
      remember: false,
      config: { zone: "auto", dorm_network: "network", auto_guard: false },
    },
  });
  expect(JSON.stringify(localStorage)).not.toContain("dummy-test-only");
});
it("switches language and requests a diagnostic only", async () => {
  setup();
  await screen.findByText("网络在线");
  fireEvent.change(screen.getByLabelText("Language / 语言"), {
    target: { value: "en" },
  });
  fireEvent.click(screen.getByText("Diagnostics"));
  expect(screen.getByText("Fake-IP filtered")).toBeTruthy();
  expect(
    screen.getByText("Virtual address filtered, tried campus fallback"),
  ).toBeTruthy();
  fireEvent.click(screen.getByText("Run diagnostics"));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("request", {
      request: { op: "doctor" },
    }),
  );
  expect(invoke).not.toHaveBeenCalledWith("request", {
    request: { op: "login" },
  });
});
it("handles unknown time and inclusive date ranges", () => {
  expect(
    percentage({ online_secs: 0, known_secs: 0, outages: 0, attempts: 0 }),
  ).toBe("—");
  expect(localRange("2026-01-01", "2026-04-01")).toBeNull();
  expect(localRange("2026-01-02", "2026-01-01")).toBeNull();
  const today = localRange("2026-01-01", "2026-01-01")!;
  expect(today.to - today.from).toBe(86399);
});
it("suppresses duplicate and initial notifications", () => {
  expect(notifyState(undefined, "Online")).toBe(false);
  expect(notifyState("Online", "Online")).toBe(false);
  expect(notifyState("NoNetwork", "Online")).toBe(true);
});
vi.stubGlobal(
  "ResizeObserver",
  class {
    observe() {}
    unobserve() {}
    disconnect() {}
  },
);

it("distinguishes the next network check from authentication cooldown", async () => {
  setup({ ...status, state: "Backoff", auth_retry_at: 8000 } as typeof status);
  await screen.findByText(/最早可再次认证/);
  expect(
    screen.getByRole("button", { name: "立即认证" }).hasAttribute("disabled"),
  ).toBe(true);
  expect(
    screen.getByRole("button", { name: "立即检测" }).hasAttribute("disabled"),
  ).toBe(false);
});
it("explains a rejected credential without offering another login", async () => {
  setup({ ...status, state: "CredentialsInvalid" });
  await screen.findByText(/更新账号或密码/);
  expect(
    screen.getByRole("button", { name: "立即认证" }).hasAttribute("disabled"),
  ).toBe(true);
});

it("keeps the account draft when cancelling keyboard navigation", async () => {
  setup();
  await screen.findByText("网络在线");
  fireEvent.keyDown(window, { ctrlKey: true, key: "," });
  fireEvent.change(screen.getByLabelText("账号"), {
    target: { value: "draft" },
  });
  fireEvent.keyDown(window, { ctrlKey: true, key: "2" });
  await screen.findByText("放弃未保存的修改？");
  fireEvent.click(screen.getByText("取消"));
  expect(screen.getByDisplayValue("draft")).toBeTruthy();
  fireEvent.click(screen.getByText("网络诊断"));
  fireEvent.click(screen.getByText("确认"));
  await screen.findByText("运行诊断");
  expect(invoke).not.toHaveBeenCalledWith("request", {
    request: expect.objectContaining({ op: "configure" }),
  });
});
it("does not authorize a network that replaces the confirmed network", async () => {
  const props = {
    t: (zh: string) => zh,
    dirty: vi.fn(),
    busy: false,
    run: vi.fn(async () => true),
    done: vi.fn(),
    welcome: false,
  };
  const fixture = {
    ...status,
    version: "test",
    detail: "",
    config: { ...status.config, dorm_network: null },
  } as Snapshot;
  const { rerender } = render(<Account {...props} s={fixture} />);
  fireEvent.click(
    screen.getByRole("switch", { name: "允许当前网络的宿舍区认证" }),
  );
  rerender(
    <Account {...props} s={{ ...fixture, network_id: "replacement" }} />,
  );
  await screen.findByText("网络已变化");
  fireEvent.click(screen.getByText("确认"));
  fireEvent.click(screen.getByText("保存设置"));
  expect(props.run).toHaveBeenCalledWith(
    expect.objectContaining({
      config: expect.objectContaining({ dorm_network: null }),
    }),
  );
});
it("checks releases only on request and distinguishes a failed check", async () => {
  vi.mocked(invoke)
    .mockResolvedValueOnce({ installed: false })
    .mockRejectedValueOnce("offline")
    .mockResolvedValueOnce("2.1.0");
  render(<About version="2.0.0" daemon="1.0.0" t={(zh) => zh} />);
  expect(screen.getByText(/版本不一致/)).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith("check_updates");
  fireEvent.click(screen.getByText("检查更新"));
  await screen.findByText(/无法获取版本列表/);
  fireEvent.click(screen.getByText("检查更新"));
  await screen.findByText(/发现新版 2.1.0/);
});
it("explains shared rate limits during discovery and before an upgrade", async () => {
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    if (cmd === "installation") return { installed: true };
    if (cmd === "check_updates") throw "Update rate limited";
  });
  render(<About version="2.0.0" t={(zh) => zh} />);
  fireEvent.click(screen.getByText("检查更新"));
  await screen.findByText(/共享出口/);
  expect(screen.queryByText(/未发现更新/)).toBeNull();
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    if (cmd === "check_updates") return "2.1.0";
    if (cmd === "install_release") throw "Update rate limited";
  });
  fireEvent.click(screen.getByText("检查更新"));
  fireEvent.click(await screen.findByText("下载并安装"));
  fireEvent.click(screen.getByText("确认"));
  await screen.findByText(/共享出口/);
});

it("never launches an update or a rollback without confirming the selected version", async () => {
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    if (cmd === "installation") return { installed: true, previous: "2.0.0" };
    if (cmd === "check_updates") return "2.2.0";
    if (cmd === "install_release") throw "Invalid update signature";
  });
  render(<About version="2.1.0" daemon="2.1.0" t={(zh) => zh} />);
  fireEvent.click(await screen.findByText("回滚到 2.0.0"));
  fireEvent.click(screen.getByText("取消"));
  expect(invoke).not.toHaveBeenCalledWith("install_release", expect.anything());
  fireEvent.click(screen.getByText("检查更新"));
  fireEvent.click(await screen.findByText("下载并安装"));
  fireEvent.click(screen.getByText("确认"));
  await screen.findByText(/安装包签名无效/);
  expect(invoke).toHaveBeenCalledWith("install_release", {
    target: "2.2.0",
    revert: false,
  });
});

it("explains recovery without silently resuming", async () => {
  setup({
    ...status,
    active: false,
    state: "Paused",
    detail: "History recovered; monitoring stopped",
  } as typeof status);
  expect(await screen.findByText(/已保留损坏的记录/)).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith("request", {
    request: { op: "resume" },
  });
});

it("explains an unverified Srun redirect without claiming the user is off campus", async () => {
  const s = {
    ...status,
    state: "Degraded",
    detail: "IPv4 Srun redirect detected but not verified",
    diagnostics: {
      ...status.diagnostics,
      session: "unknown",
      secondary: "srun",
    },
  };
  setup(s);
  await screen.findByText(/检测到深澜 IPv4 认证页/);
  fireEvent.click(screen.getByText("网络诊断"));
  expect(screen.getByText("深澜 IPv4 重定向")).toBeTruthy();
});

it("offers a preview upgrade on Overview and only installs on click", async () => {
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    if (cmd === "installation") return { installed: true };
    if (cmd === "check_updates") return "2.0.0-beta.6";
    if (cmd === "install_release") throw "Invalid update signature";
  });
  render(<About mode="banner" version="2.0.0-beta.5" t={(zh) => zh} />);
  const action = await screen.findByText("一键更新并重启");
  expect(invoke).not.toHaveBeenCalledWith("install_release", expect.anything());
  fireEvent.click(action);
  await screen.findByText(/安装包签名无效/);
  expect(invoke).toHaveBeenCalledWith("install_release", {
    target: "2.0.0-beta.6",
    revert: false,
  });
});
it("reuses the daily result and keeps deferred updates accessible in About", async () => {
  localStorage.setItem("releaseFor", "2.0.0-beta.5");
  localStorage.setItem("lastReleaseCheck", String(Date.now()));
  localStorage.setItem("newRelease", "2.0.0-beta.6");
  vi.mocked(invoke).mockResolvedValue({ installed: true });
  const props = { version: "2.0.0-beta.5", t: (zh: string) => zh };
  const view = render(<About {...props} mode="banner" />);
  fireEvent.click(await screen.findByText("稍后"));
  expect(screen.queryByText("一键更新并重启")).toBeNull();
  view.rerender(<About {...props} />);
  expect(screen.getByText("下载并安装")).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith("check_updates");
});
it("honors disabled checks and never offers setup on portable copies", async () => {
  localStorage.setItem("checkUpdates", "no");
  vi.mocked(invoke)
    .mockResolvedValueOnce({ installed: false })
    .mockResolvedValueOnce("2.1.0");
  render(<About version="2.0.0-beta.5" t={(zh) => zh} />);
  await screen.findByText(/便携版/);
  expect(invoke).not.toHaveBeenCalledWith("check_updates");
  fireEvent.click(screen.getByText("检查更新"));
  await screen.findByText(/发现新版 2.1.0/);
  expect(screen.queryByText("下载并安装")).toBeNull();
});

it("distinguishes inconclusive checks from unobserved time and avoids false perfect rounding", () => {
  const sample = {
    known_secs: 3600,
    online_secs: 3600,
    uncertain_secs: 1200,
    outages: 0,
    attempts: 0,
  };
  expect(percentage(sample)).toBe("75%");
  expect(fraction(4800, 9600)).toBe("50%");
  expect(percentage({ ...sample, uncertain_secs: 1 })).toBe(">99.9%");
  expect(percentage({ ...sample, uncertain_secs: 0 })).toBe("100%");
  expect(percentage({ ...sample, known_secs: 0, online_secs: 0 })).toBe("0%");
});
