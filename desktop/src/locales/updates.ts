// SPDX-License-Identifier: AGPL-3.0-or-later
export const updatesEnglish = {
  "about.localBuild": "Locally maintained build. No signed update channel is configured; upstream releases will not replace your custom features. Use an installer supplied by your maintainer.",
  "about.channelReady": "A signed update channel is configured. No update check has been made.",
  "update.channelUnconfigured": "This local build has no signed update channel.",
  "update.channelInvalid": "The signed update channel needs a valid publisher configuration. Contact your maintainer.",
  "update.inProgress": "An update is already in progress.",
  "update.notAvailable": "No newer signed release is available on this channel.",
  "update.stateUnavailable": "Environment state is not confirmed. The current version was kept; restart Fury and check your environments before updating.",
  "app.updateFailed": "The update did not install: {message}. The current version remains in place.",
};

export const updatesChinese: Record<keyof typeof updatesEnglish, string> = {
  "about.localBuild": "当前为本地维护版本，尚未配置签名更新渠道。上游更新不会覆盖定制功能；请使用维护者提供的安装包更新。",
  "about.channelReady": "已配置签名更新渠道，尚未检查新版本。",
  "update.channelUnconfigured": "当前本地版本尚未配置签名更新渠道。",
  "update.channelInvalid": "签名更新渠道需要完整的发行者配置，请联系维护者处理。",
  "update.inProgress": "更新正在进行中。",
  "update.notAvailable": "当前渠道尚无更新的签名版本。",
  "update.stateUnavailable": "环境状态尚未确认，当前版本已保留。请重新打开 Fury 并核对环境后再更新。",
  "app.updateFailed": "更新未能安装：{message}。当前版本保持不变。",
};
