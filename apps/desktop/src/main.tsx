import { version } from "../package.json";
import { About } from "./about";
import { createRoot } from "react-dom/client";
import {
  useState,
  useEffect,
  useLayoutEffect,
  useRef,
  lazy,
  Suspense,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import {
  Sun,
  Moon,
  Monitor,
  Bell,
  PowerSquare,
  PanelsTopLeft,
  Palette,
  Check,
  LayoutDashboard,
  Stethoscope,
  ChartColumn,
  History as HistoryIcon,
  Settings,
  Info,
  ShieldCheck,
  CloudOff,
  Power,
} from "lucide-react";
import {
  rpc,
  states,
  notifyState,
  translate,
  type Snapshot,
  type Entry,
  type Request,
  type T,
} from "./model";
import { Overview, Diagnostics, History, pair } from "./views";
import { Account, Timers, Toggle, Confirm } from "./settings";
import "./style.css";

const Trends = lazy(() => import("./trends"));
function usePreference(key: string, init: string) {
  const [value, set] = useState(() => localStorage.getItem(key) ?? init);
  return [
    value,
    (v: string) => {
      localStorage.setItem(key, v);
      set(v);
    },
  ] as const;
}

export function App() {
  const [lang, setLang] = usePreference("language", "zh"),
    [theme, setTheme] = usePreference("theme", "system"),
    [notify, setNotify] = usePreference("notify", "on"),
    [seen, setSeen] = usePreference("setup", "no");
  const t: T = (zh, en) => (lang === "zh" ? zh : en);
  const pages = [
    t("概览", "Overview"),
    t("网络诊断", "Diagnostics"),
    t("连接统计", "Statistics"),
    t("活动记录", "Activity"),
    t("设置", "Settings"),
    t("关于", "About"),
  ];
  const [page, go] = useState(0),
    [s, set] = useState<Snapshot>(),
    [failed, fail] = useState(false),
    [busy, block] = useState(false),
    [message, say] = useState(""),
    [entries, logs] = useState<Entry[] | null>(null),
    [quit, ask] = useState(false),
    [revision, reset] = useState(0);
  const [accountDirty, markAccount] = useState(false),
    [timingDirty, markTiming] = useState(false),
    [destination, route] = useState<number | null>(null);
  const dirty = accountDirty || timingDirty;
  function navigate(target: number) {
    if (target === page || busy) return;
    if (dirty) route(target);
    else go(target);
  }
  const [available, showRelease] = useState("");
  const [prefs, setPrefs] = useState<{
    startup: boolean | null;
    hidden: boolean;
    tray: boolean;
  }>();
  const seq = useRef(0),
    prev = useRef<string | undefined>(undefined),
    main = useRef<HTMLElement>(null);
  function unavailable() {
    fail(true);
    set(undefined);
  }
  async function poll() {
    const n = ++seq.current;
    try {
      const next = await rpc<Snapshot>({ op: "status" });
      if (n === seq.current) {
        set(next);
        fail(false);
      }
    } catch {
      if (n === seq.current) unavailable();
    }
  }
  async function run(r: Request) {
    if (busy) return false;
    block(true);
    say("");
    try {
      if (r.op === "export") {
        if (!(await invoke<boolean>("export_report"))) return false;
      } else if (r.op === "shutdown") {
        await invoke("quit_all");
        return true;
      } else if (r.op === "preferences")
        setPrefs(await invoke("preferences", { changes: r }));
      else {
        await rpc(r);
        await poll();
        if (r.op === "clear") logs([]);
      }
      const confirmations: Record<string, string> = {
        configure: t("设置已保存", "Settings saved"),
        preferences: t("偏好已更新", "Preferences saved"),
        export: t("脱敏报告已导出", "Report exported"),
        import: t("导入成功，守护已暂停", "Imported. Monitoring paused."),
        clear: t("活动和统计已清空", "Activity and statistics cleared"),
        pause: t("已暂停自动检测", "Monitoring paused"),
        resume: t("已恢复自动检测", "Monitoring resumed"),
        doctor: t(
          "正在检测连接，不会提交账号",
          "Checking connectivity without signing in",
        ),
      };
      say(confirmations[r.op] ?? t("已提交", "Requested"));
      return true;
    } catch (e) {
      say(
        typeof e === "string"
          ? translate(t, e)
          : t("操作失败，请重试。", "Operation failed. Retry."),
      );
      return false;
    } finally {
      block(false);
    }
  }
  useLayoutEffect(() => {
    document.documentElement.lang = lang;
    document.documentElement.dataset.theme = theme;
  }, [lang, theme]);
  useEffect(() => {
    if (message) {
      const id = setTimeout(() => say(""), 5000);
      return () => clearTimeout(id);
    }
  }, [message]);
  useEffect(() => {
    invoke<NonNullable<typeof prefs>>("preferences", { changes: {} })
      .then(setPrefs)
      .catch(() => {});
  }, []);
  useEffect(() => {
    const events = [
      listen<number>("navigate", (e) => navigate(e.payload)),
      listen<string>("tray-error", (e) => say(translate(t, e.payload))),
      listen("refresh", () => {
        void poll();
      }),
    ];
    for (const event of events) void event.catch(() => {});
    return () => {
      for (const event of events) void event.then((fn) => fn()).catch(() => {});
    };
  }, [page, dirty, busy, lang]);
  useLayoutEffect(() => {
    function shortcut(event: KeyboardEvent) {
      if (
        !event.ctrlKey ||
        event.altKey ||
        event.shiftKey ||
        document.querySelector('[role="dialog"]')
      )
        return;
      if (event.key === ",") {
        event.preventDefault();
        navigate(4);
      }
      if (/^[1-6]$/.test(event.key)) {
        event.preventDefault();
        navigate(Number(event.key) - 1);
      }
    }
    window.addEventListener("keydown", shortcut);
    return () => window.removeEventListener("keydown", shortcut);
  }, [page, dirty, busy]);
  useEffect(() => {
    main.current?.scrollTo?.(0, 0);
  }, [page]);
  useEffect(() => {
    if (busy) return;
    let live = true;
    let timer: number | undefined;
    async function tick() {
      await poll();
      if (live)
        timer = window.setTimeout(
          tick,
          failed ? 10000 : document.hidden ? 15000 : 3000,
        );
    }
    const visible = () => {
      if (!document.hidden) void poll();
    };
    document.addEventListener("visibilitychange", visible);
    void tick();
    return () => {
      document.removeEventListener("visibilitychange", visible);
      live = false;
      clearTimeout(timer);
      seq.current++;
    };
  }, [busy, failed]);
  useEffect(() => {
    if (!s) {
      if (failed)
        invoke("indicator", {
          state: "Unavailable",
          active: false,
          configured: false,
          label: t("服务不可用", "Unavailable"),
          english: lang === "en",
          alert: false,
        }).catch(() => {});
      return;
    }
    const alert = notify === "on" && notifyState(prev.current, s.state);
    if (
      !["Checking", "Initializing", "Verifying", "Authenticating"].includes(
        s.state,
      )
    )
      prev.current = s.state;
    invoke("indicator", {
      state: s.state,
      active: s.active,
      configured: s.configured,
      label: t(...pair(states, s.state)),
      english: lang === "en",
      alert,
    }).catch(() => {});
  }, [s?.state, s?.active, s?.configured, lang, failed]);
  useEffect(() => {
    if (!s || ![0, 3].includes(page)) return;
    let live = true;
    rpc<Entry[]>({ op: "logs", limit: page === 0 ? 3 : 500 })
      .then((v) => {
        if (live) logs(v);
      })
      .catch(() => {
        if (live) {
          logs([]);
          say(t("活动记录读取失败", "History unavailable"));
        }
      });
    return () => {
      live = false;
    };
  }, [page, s?.last_check, s?.state, revision]);
  const welcome = !!s && !s.configured && seen !== "yes" && page === 0;
  const finish = () => {
    setSeen("yes");
    reset((n) => n + 1);
    if (welcome) go(0);
  };
  const props = { t, busy, run };
  return (
    <div className="frame">
      <aside>
        <div className="brand">
          <span>
            <ShieldCheck />
          </span>
          <div>
            SZU<small>{t("校园网守护", "Net Guardian")}</small>
          </div>
        </div>
        <nav>
          {[
            LayoutDashboard,
            Stethoscope,
            ChartColumn,
            HistoryIcon,
            Settings,
            Info,
          ].map((Icon, i) => (
            <button
              key={i}
              aria-current={i === page ? "page" : undefined}
              title={pages[i] + " · Ctrl+" + (i + 1)}
              onClick={() => navigate(i)}
            >
              <Icon />
              {pages[i]}
              {i === 5 && available && (
                <span
                  className="dot Online"
                  title={available}
                  aria-label={t("有新版本", "Update available")}
                />
              )}
            </button>
          ))}
        </nav>
        <div className="build-number">v{version}</div>
        <button className="ghost" disabled={busy} onClick={() => ask(true)}>
          <Power />
          {t("退出守护", "Quit all")}
        </button>
      </aside>
      <main ref={main}>
        <header>
          <h1>{welcome ? t("欢迎使用", "Welcome") : pages[page]}</h1>
          <div className="tools">
            <div
              className="appearance"
              role="group"
              aria-label={t("配色模式", "Color mode")}
            >
              {(
                [
                  ["light", Sun, t("浅色", "Light")],
                  ["dark", Moon, t("深色", "Dark")],
                  ["system", Monitor, t("跟随系统", "System")],
                ] as const
              ).map(([id, Icon, label]) => (
                <button
                  key={id}
                  type="button"
                  title={label}
                  aria-label={label}
                  aria-pressed={theme === id}
                  onClick={() => setTheme(id)}
                >
                  <Icon />
                </button>
              ))}
            </div>
            <select
              aria-label="Language / 语言"
              value={lang}
              onChange={(e) => setLang(e.target.value)}
            >
              <option value="zh">简体中文</option>
              <option value="en">English</option>
            </select>
          </div>
        </header>
        <div className="stack">
          <About
            t={t}
            version={version}
            daemon={s?.version}
            mode={
              page === 5 ? "full" : page === 0 && !welcome ? "banner" : "hidden"
            }
            onRelease={showRelease}
            block={block}
            busy={busy}
          />
          {page === 5 ? null : !s ? (
            <section className="card stack items-center py-16">
              <CloudOff />
              <h2>
                {failed
                  ? t("无法连接后台服务", "Daemon unavailable")
                  : t("正在连接…", "Connecting…")}
              </h2>
              {failed && (
                <>
                  <p>
                    {t(
                      "正在自动重试，连续失败后最多等待 5 分钟。请确认 szu-netd 与桌面程序在同一目录。",
                      "Retrying automatically with up to 5 minutes between launches. Check that szu-netd is beside the app.",
                    )}
                  </p>
                  <button onClick={poll}>{t("重新连接", "Retry")}</button>
                </>
              )}
            </section>
          ) : welcome ? (
            <Account
              {...props}
              s={s}
              welcome
              done={finish}
              dirty={markAccount}
            />
          ) : page === 0 ? (
            <>
              <Overview {...props} s={s} settings={() => navigate(4)} />
              <History
                {...props}
                entries={entries?.slice(0, 3) ?? null}
                more={() => navigate(3)}
              />
            </>
          ) : page === 1 ? (
            <Diagnostics {...props} s={s} settings={() => navigate(4)} />
          ) : page === 2 ? (
            <Suspense fallback={<p>{t("读取中…", "Loading…")}</p>}>
              <Trends t={t} />
            </Suspense>
          ) : page === 3 ? (
            <History {...props} entries={entries} />
          ) : null}
          {page === 4 && s && (
            <>
              <section className="card appearance-card">
                <h2>
                  <Palette />
                  {t("外观", "Appearance")}
                </h2>
                <div
                  className="theme-tiles"
                  role="group"
                  aria-label={t("主题选择", "Theme picker")}
                >
                  {(
                    [
                      ["light", Sun, t("浅色", "Light")],
                      ["dark", Moon, t("深色", "Dark")],
                      ["system", Monitor, t("跟随系统", "System")],
                    ] as const
                  ).map(([id, Icon, label]) => (
                    <button
                      key={id}
                      aria-pressed={theme === id}
                      onClick={() => setTheme(id)}
                    >
                      <span className={"swatch " + id} aria-hidden>
                        <i />
                        <i />
                        <i />
                      </span>
                      <span>
                        <Icon />
                        {label}
                        {theme === id && <Check />}
                      </span>
                    </button>
                  ))}
                </div>
              </section>
              <section className="card preferences">
                <h2>
                  <Settings />
                  {t("常规", "General")}
                </h2>
                <Toggle
                  icon={<Bell />}
                  label={t("状态变化通知", "Status notifications")}
                  value={notify === "on"}
                  onChange={(v) => setNotify(v ? "on" : "off")}
                />
                <Toggle
                  icon={<PowerSquare />}
                  label={t("开机自动启动", "Launch at login")}
                  value={!!prefs?.startup}
                  disabled={busy || prefs?.startup == null}
                  onChange={(startup) => run({ op: "preferences", startup })}
                />
                <Toggle
                  icon={<PanelsTopLeft />}
                  label={t("启动时隐藏窗口", "Start hidden")}
                  value={!!prefs?.hidden}
                  disabled={busy || !prefs?.tray}
                  onChange={(hidden) => run({ op: "preferences", hidden })}
                />
                {prefs && !prefs.tray && (
                  <p>
                    {t(
                      "托盘不可用。关闭窗口将退出桌面端，后台服务继续运行。",
                      "Tray unavailable. Closing the window exits the UI and keeps the daemon running.",
                    )}
                  </p>
                )}
                {s && (
                  <Toggle
                    icon={<ShieldCheck />}
                    label={t("自动守护校园网", "Auto guard")}
                    value={s.config.auto_guard}
                    disabled={busy}
                    onChange={(auto_guard) =>
                      run({ op: "configure", config: { auto_guard } })
                    }
                  />
                )}
              </section>
              {s && (
                <>
                  <Account
                    dirty={markAccount}
                    key={revision}
                    {...props}
                    s={s}
                    welcome={false}
                    done={finish}
                  />
                  <Timers
                    {...props}
                    s={s}
                    dirty={markTiming}
                    key={[
                      s.config.interval,
                      s.config.timeout,
                      s.config.auth_timeout,
                    ].join("-")}
                  />
                </>
              )}
            </>
          )}
        </div>
      </main>
      {message && (
        <div className="toast" role="status">
          {message}
        </div>
      )}
      <Confirm
        show={destination !== null}
        title={t("放弃未保存的修改？", "Discard unsaved changes?")}
        description={t(
          "离开本页会丢失尚未保存的账号或检测参数。",
          "Leaving this page discards pending account and timing changes.",
        )}
        cancel={() => route(null)}
        confirm={() => {
          if (destination !== null) go(destination);
          route(null);
        }}
        t={t}
      />
      <Confirm
        show={quit}
        title={t("退出守护？", "Quit Guardian?")}
        description={
          dirty
            ? t(
                "未保存的修改将丢失，桌面端和后台服务都将退出。",
                "Unsaved edits will be lost and both processes will stop.",
              )
            : t(
                "这将关闭桌面端并停止后台服务。",
                "The desktop app and background daemon will both stop.",
              )
        }
        cancel={() => ask(false)}
        confirm={() => {
          ask(false);
          void run({ op: "shutdown" });
        }}
        t={t}
      />
    </div>
  );
}
const root = document.getElementById("root");
if (root) createRoot(root).render(<App />);
