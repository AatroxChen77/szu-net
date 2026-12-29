import { useEffect, useState, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  ShieldCheck,
  RefreshCw,
  Keyboard,
  CircleCheck,
  RotateCcw,
  Download,
  CloudDownload,
} from "lucide-react";
import { Confirm, Toggle } from "./settings";
import type { T } from "./model";

export function About({
  t,
  version,
  daemon,
  mode = "full",
  onRelease,
  block,
  busy = false,
}: {
  t: T;
  version: string;
  daemon?: string;
  mode?: "full" | "banner" | "hidden";
  onRelease?: (v: string) => void;
  block?: (v: boolean) => void;
  busy?: boolean;
}) {
  const [check, setCheck] = useState<
    "idle" | "checking" | "failed" | "limited" | "done"
  >("idle");
  const limited = t(
    "GitHub 暂时限制了请求，VPN 共享出口可能已用完额度。请稍后再试，无需登录或关闭 VPN。",
    "GitHub temporarily limited requests. A shared VPN address may have reached its quota. Try again later. No sign-in or VPN changes are needed.",
  );
  const unreachable = t(
    "无法获取版本列表，请检查 GitHub 连接后重试。",
    "Could not reach GitHub releases. Check your connection and retry.",
  );
  const [latest, setLatest] = useState<string | null>(null);
  const [installation, info] = useState<{
    installed: boolean;
    previous?: string;
  }>();
  const [auto, setAuto] = useState(
    () =>
      (localStorage.getItem("checkUpdates") ??
        (version.includes("-") ? "yes" : "no")) === "yes",
  );
  const [plan, select] = useState<{ target: string; revert: boolean }>();
  const [installing, setInstalling] = useState(false);
  const [error, report] = useState("");
  useEffect(() => {
    void invoke<{ installed: boolean; previous?: string }>("installation")
      .then(info)
      .catch(() => {});
  }, []);
  const generation = useRef(0);
  const [later, defer] = useState("");
  useEffect(() => {
    onRelease?.(latest ?? "");
  }, [latest, onRelease]);
  useEffect(() => {
    if (!auto) return;
    function refresh() {
      const age = Date.now() - Number(localStorage.getItem("lastReleaseCheck"));
      if (
        localStorage.getItem("releaseFor") === version &&
        age >= 0 &&
        age < 86400000
      ) {
        setLatest(localStorage.getItem("newRelease") || null);
        setCheck("done");
        return;
      }
      void updates(true);
    }
    refresh();
    const id = setInterval(refresh, 3600000);
    return () => {
      generation.current++;
      clearInterval(id);
    };
  }, [auto, version]);
  async function install(selection = plan) {
    if (!selection || installing || busy) return;
    select(undefined);
    setInstalling(true);
    block?.(true);
    report("");
    try {
      await invoke("install_release", selection);
    } catch (e) {
      const errors: Record<string, string> = {
        "Update rate limited": limited,
        "Update check failed": unreachable,
        "Package unavailable": t(
          "无法下载安装包或签名，请检查 GitHub 下载连接后重试。",
          "Cannot download setup or its signature. Check GitHub downloads and retry.",
        ),
        "Release changed": t(
          "发行版本已变化，请在「关于」重新检查更新。",
          "Release changed. Check again in About.",
        ),
        "No signed rollback package": t(
          "无法取得已签名的当前版本，已取消升级以保留回滚能力。",
          "No signed rollback copy available. Upgrade cancelled.",
        ),
        "Invalid update signature": t(
          "安装包签名无效，已阻止安装。",
          "Invalid signature. Installation blocked.",
        ),
        "Cannot store update": t(
          "无法读写更新缓存，请检查磁盘空间和权限。",
          "Check update cache permissions and disk space.",
        ),
      };
      report(
        typeof e === "string" && Object.prototype.hasOwnProperty.call(errors, e)
          ? errors[e]
          : t(
              "安装未能启动。请检查连接、发行版和签名文件后重试。",
              "Could not launch setup. Check the connection, release and signature files.",
            ),
      );
    } finally {
      setInstalling(false);
      block?.(false);
    }
  }
  async function updates(background = false) {
    const id = ++generation.current;
    if (!background) {
      setCheck("checking");
      report("");
      defer("");
    }
    try {
      const result = await invoke<string | null>("check_updates");
      if (id !== generation.current) return;
      const next = typeof result === "string" ? result : null;
      localStorage.setItem("lastReleaseCheck", String(Date.now()));
      localStorage.setItem("releaseFor", version);
      localStorage.setItem("newRelease", next ?? "");
      setLatest(next);
      setCheck("done");
    } catch (e) {
      if (!background && id === generation.current)
        setCheck(e === "Update rate limited" ? "limited" : "failed");
    }
  }
  const progress = installing && (
    <p role="status">
      {t(
        "正在准备并验证安装包，请勿退出…",
        "Preparing and verifying setup. Keep the app open…",
      )}
    </p>
  );
  if (mode === "hidden") return null;
  if (mode === "banner") {
    if (!latest || later === latest || !installation?.installed) return null;
    return (
      <article className="card stack">
        <div className="row">
          <h2>
            <RefreshCw />
            {t("发现新版 ", "New release ")}
            {latest}
          </h2>
          <button disabled={busy || installing} onClick={() => defer(latest)}>
            {t("稍后", "Later")}
          </button>
        </div>
        <p>
          {t(
            "将下载并验签，保留回滚包后重启守护。未保存的会话密码会丢失。",
            "Verify the download, keep a rollback copy and restart Guardian. Session passwords will be lost.",
          )}
        </p>
        <button
          className="primary w-fit"
          disabled={busy || installing}
          onClick={() => void install({ target: latest, revert: false })}
        >
          {t("一键更新并重启", "Update and restart")}
        </button>
        {progress}
        {error && <p role="alert">{error}</p>}
      </article>
    );
  }
  return (
    <>
      <article className="card product">
        <div className="product-title">
          <span>
            <ShieldCheck />
          </span>
          <div>
            <h2>SZU Network Guardian</h2>
            <p>
              {t("深圳大学校园网守护", "Shenzhen University network guardian")}
            </p>
          </div>
          <b>
            {version.includes("-")
              ? t("预览版", "Preview")
              : t("正式版", "Stable")}
          </b>
        </div>
        <div className="versions">
          <span>
            {t("桌面端", "Desktop")} <code>{version}</code>
          </span>
          <span>
            {t("后台服务", "Daemon")} <code>{daemon ?? "—"}</code>
            {daemon === version && (
              <CircleCheck aria-label={t("版本一致", "Versions match")} />
            )}
          </span>
        </div>
        {daemon && daemon !== version && (
          <p role="alert">
            {t(
              "版本不一致，请从托盘退出全部程序，再从同一目录启动新版。",
              "Version mismatch. Quit both processes and restart from the same folder.",
            )}
          </p>
        )}
      </article>
      <article className="card updates stack">
        <div className="row">
          <h2>
            <CloudDownload />
            {t("软件更新", "Software updates")}
          </h2>
          <button
            className="primary"
            disabled={check === "checking" || installing}
            onClick={() => void updates()}
          >
            <RefreshCw />
            {check === "checking"
              ? t("正在检查…", "Checking…")
              : t("检查更新", "Check for updates")}
          </button>
        </div>
        <Toggle
          value={auto}
          label={t("每天自动检查更新", "Check for updates daily")}
          onChange={(v) => {
            localStorage.setItem("checkUpdates", v ? "yes" : "no");
            setAuto(v);
            if (!v) {
              setCheck("idle");
              setLatest(null);
            }
          }}
        />
        <p>
          {version.includes("-")
            ? t("包含预览版。", "Includes previews. ")
            : t("仅正式版。", "Stable only. ")}
          {t(
            "更新前校验签名，账号和日志保留在本机。",
            "Updates are signature checked. Accounts and logs stay on device.",
          )}
        </p>
        {check === "failed" && <p role="alert">{unreachable}</p>}
        {check === "limited" && <p role="alert">{limited}</p>}
        {check === "done" && (
          <p className="release-state" role="status">
            {latest ? <Download /> : <CircleCheck />}
            {latest
              ? t("发现新版 ", "New release ") + latest
              : t("当前为最新版本", "No newer public release found.")}
          </p>
        )}
        {installation?.installed && (
          <div className="flex gap-2 flex-wrap">
            {latest && check === "done" && (
              <button
                className="primary"
                disabled={installing}
                onClick={() => select({ target: latest, revert: false })}
              >
                {t("下载并安装", "Download and install")}
              </button>
            )}
            {installation.previous && (
              <button
                disabled={installing}
                onClick={() =>
                  select({ target: installation.previous!, revert: true })
                }
              >
                <RotateCcw />
                {t("回滚到 ", "Roll back to ")}
                {installation.previous}
              </button>
            )}
          </div>
        )}
        {installation?.installed === false && (
          <p>
            {t(
              "便携版请完整解压到新目录，保留旧目录以便回退。",
              "Extract portable updates to a new folder. Keep the previous folder for rollback.",
            )}
          </p>
        )}
        {progress}
        {error && <p role="alert">{error}</p>}
        <Confirm
          show={!!plan}
          title={
            (plan?.revert
              ? t("回滚到 ", "Roll back to ")
              : t("升级到 ", "Upgrade to ")) + (plan?.target ?? "")
          }
          description={t(
            "校验通过后将关闭桌面端和后台，运行安装程序并重启。未保存的会话密码会丢失。回滚仅更换程序，不还原历史数据。",
            "Setup will close both processes and restart the app after verification. Session passwords are lost. Rollback changes binaries only.",
          )}
          cancel={() => select(undefined)}
          confirm={() => void install()}
          t={t}
        />
        <code className="select-text text-xs">
          https://github.com/AatroxChen77/szu-net/releases
        </code>
      </article>
      <article className="card stack shortcuts">
        <h2>
          <Keyboard />
          {t("快捷键", "Shortcuts")}
        </h2>
        <div className="row">
          {t("切换左侧页面", "Switch sections")}
          <kbd>Ctrl + 1 – 6</kbd>
        </div>
        <div className="row">
          {t("打开设置", "Open settings")}
          <kbd>Ctrl + ,</kbd>
        </div>
      </article>
    </>
  );
}
