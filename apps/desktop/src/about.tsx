import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ShieldCheck, RefreshCw, Keyboard } from "lucide-react";
import { Confirm, Toggle } from "./settings";
import type { T } from "./model";

export function About({
  t,
  version,
  daemon,
}: {
  t: T;
  version: string;
  daemon?: string;
}) {
  const [check, setCheck] = useState<"idle" | "checking" | "failed" | "done">(
    "idle",
  );
  const [latest, setLatest] = useState<string | null>(null);
  const [installation, info] = useState<{
    installed: boolean;
    previous?: string;
  }>();
  const [auto, setAuto] = useState(
    () => localStorage.getItem("checkUpdates") === "yes",
  );
  const [plan, select] = useState<{ target: string; revert: boolean }>();
  const [installing, setInstalling] = useState(false);
  const [error, report] = useState("");
  useEffect(() => {
    void invoke<{ installed: boolean; previous?: string }>("installation")
      .then(info)
      .catch(() => {});
  }, []);
  async function install() {
    if (!plan || installing) return;
    select(undefined);
    setInstalling(true);
    report("");
    try {
      await invoke("install_release", plan);
    } catch (e) {
      report(
        e === "No signed rollback package"
          ? t(
              "无法取得已签名的当前版本，已取消升级以保留回滚能力。",
              "No signed rollback copy available. Upgrade cancelled.",
            )
          : e === "Invalid update signature"
            ? t(
                "安装包签名无效，已阻止安装。",
                "Invalid signature. Installation blocked.",
              )
            : e === "Cannot store update"
              ? t(
                  "无法读写更新缓存，请检查磁盘空间和权限。",
                  "Check update cache permissions and disk space.",
                )
              : t(
                  "安装未能启动。请检查连接、发行版和签名文件后重试。",
                  "Could not launch setup. Check the connection, release and signature files.",
                ),
      );
    } finally {
      setInstalling(false);
    }
  }
  async function updates() {
    setCheck("checking");
    try {
      setLatest(await invoke<string | null>("check_updates"));
      setCheck("done");
    } catch {
      setCheck("failed");
    }
  }
  return (
    <>
      <article className="card stack">
        <h2>
          <ShieldCheck />
          SZU Network Guardian
        </h2>
        <p>
          {t(
            "深圳大学校园网连接检测与自动认证。配置和活动记录保存在本机。",
            "SZU connectivity checks and sign-in. Settings and activity stay on this device.",
          )}
        </p>
        <div className="row">
          {t("桌面端", "Desktop")}
          <code>{version}</code>
        </div>
        <div className="row">
          {t("后台服务", "Daemon")}
          <code>{daemon ?? "—"}</code>
        </div>
        {daemon && daemon !== version && (
          <p role="alert">
            {t(
              "版本不一致，请从托盘退出全部程序，再从同一目录启动新版。",
              "Version mismatch. Quit both processes and restart from the same folder.",
            )}
          </p>
        )}
        <p>
          {t(
            "查询 GitHub 公开发行版，含预览版。不会发送账号或日志。安装前需确认并校验签名。",
            "Checks public GitHub releases, including previews. No account or logs are sent. Installation requires confirmation and a verified signature.",
          )}
        </p>
        <Toggle
          value={auto}
          label={t("每天自动检查更新", "Check for updates daily")}
          onChange={(v) => {
            localStorage.setItem("checkUpdates", v ? "yes" : "no");
            setAuto(v);
            window.dispatchEvent(new Event("update-preference"));
          }}
        />
        <button
          className="w-fit"
          disabled={check === "checking" || installing}
          onClick={updates}
        >
          <RefreshCw />
          {check === "checking"
            ? t("正在检查…", "Checking…")
            : t("检查更新", "Check for updates")}
        </button>
        {check === "failed" && (
          <p role="alert">
            {t(
              "无法获取版本列表，请检查 GitHub 连接后重试。",
              "Could not reach GitHub releases. Check your connection and retry.",
            )}
          </p>
        )}
        {check === "done" && (
          <p role="status">
            {latest
              ? t("发现新版 ", "New release ") + latest
              : t("未发现更新的公开版本。", "No newer public release found.")}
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
        {installing && (
          <p role="status">
            {t(
              "正在准备并验证安装包，请勿退出…",
              "Preparing and verifying setup. Keep the app open…",
            )}
          </p>
        )}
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
          confirm={install}
          t={t}
        />
        <code className="select-text text-xs">
          https://github.com/AatroxChen77/szu-net/releases
        </code>
      </article>
      <article className="card stack">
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
