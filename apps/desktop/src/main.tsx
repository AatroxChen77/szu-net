import { createRoot } from "react-dom/client";
import { useState, useEffect, useRef, lazy, Suspense } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import {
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
      say(
        ["configure", "preferences", "export", "import", "clear"].includes(r.op)
          ? t("已完成", "Done")
          : t("已提交", "Requested"),
      );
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
  useEffect(() => {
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
    const unsub = listen<number>("navigate", (e) => go(e.payload)).catch(
      () => undefined,
    );
    return () => {
      void unsub.then((fn) => fn?.());
    };
  }, []);
  useEffect(() => {
    main.current?.scrollTo?.(0, 0);
  }, [page]);
  useEffect(() => {
    if (busy) return;
    let live = true;
    let timer: number | undefined;
    async function tick() {
      await poll();
      if (live) timer = window.setTimeout(tick, failed ? 10000 : 3000);
    }
    void tick();
    return () => {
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
          label: t("服务不可用", "Unavailable"),
          english: lang === "en",
          alert: false,
        }).catch(() => {});
      return;
    }
    const alert = notify === "on" && notifyState(prev.current, s.state);
    if (!["Checking", "Initializing", "Verifying", "Authenticating"].includes(s.state))
      prev.current = s.state;
    invoke("indicator", {
      state: s.state,
      label: t(...pair(states, s.state)),
      english: lang === "en",
      alert,
    }).catch(() => {});
  }, [s?.state, lang, failed]);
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
              onClick={() => go(i)}
            >
              <Icon />
              {pages[i]}
            </button>
          ))}
        </nav>
        <button className="ghost" onClick={() => ask(true)}>
          <Power />
          {t("退出守护", "Quit all")}
        </button>
      </aside>
      <main ref={main}>
        <header>
          <h1>{welcome ? t("欢迎使用", "Welcome") : pages[page]}</h1>
          <select
            aria-label="Language / 语言"
            value={lang}
            onChange={(e) => setLang(e.target.value)}
          >
            <option value="zh">简体中文</option>
            <option value="en">English</option>
          </select>
        </header>
        <div className="stack">
          {page === 5 ? (
            <article className="card stack">
              <h2>
                <ShieldCheck />
                SZU Network Guardian
              </h2>
              <p>
                {t("桌面端", "Desktop")} 2.0.0-alpha.2 ·{" "}
                {t("后台服务", "Daemon")} {s?.version ?? "—"}
              </p>
              <p>
                {t(
                  "用于深圳大学校园网连接检测与自动认证。仅使用本人获授权的账号。",
                  "Connectivity monitoring and automatic sign-in for SZU. Use only your own authorized account.",
                )}
              </p>
              <p>
                {t(
                  "配置与活动记录保存在本机。",
                  "Configuration and activity are stored locally.",
                )}
              </p>
            </article>
          ) : !s ? (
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
            <Account {...props} s={s} welcome done={finish} />
          ) : page === 0 ? (
            <>
              <Overview {...props} s={s} />
              <History
                {...props}
                entries={entries?.slice(0, 3) ?? null}
                more={() => go(3)}
              />
            </>
          ) : page === 1 ? (
            <Diagnostics {...props} s={s} />
          ) : page === 2 ? (
            <Suspense fallback={<p>{t("读取中…", "Loading…")}</p>}>
              <Trends t={t} />
            </Suspense>
          ) : page === 3 ? (
            <History {...props} entries={entries} />
          ) : null}
          {page === 4 && (
            <>
              <section className="card stack">
                <h2>{t("常规", "General")}</h2>
                <label className="row">
                  {t("外观", "Appearance")}
                  <select
                    value={theme}
                    onChange={(e) => setTheme(e.target.value)}
                  >
                    <option value="system">{t("跟随系统", "System")}</option>
                    <option value="light">{t("浅色", "Light")}</option>
                    <option value="dark">{t("深色", "Dark")}</option>
                  </select>
                </label>
                <Toggle
                  label={t("状态变化通知", "Status notifications")}
                  value={notify === "on"}
                  onChange={(v) => setNotify(v ? "on" : "off")}
                />
                <Toggle
                  label={t("开机自动启动", "Launch at login")}
                  value={!!prefs?.startup}
                  disabled={busy || prefs?.startup == null}
                  onChange={(startup) => run({ op: "preferences", startup })}
                />
                <Toggle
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
                    key={revision}
                    {...props}
                    s={s}
                    welcome={false}
                    done={finish}
                  />
                  <Timers {...props} s={s} />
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
        show={quit}
        title={t("退出守护？", "Quit Guardian?")}
        description={t(
          "这将关闭桌面端并停止后台服务。",
          "The desktop app and background daemon will both stop.",
        )}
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
