// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

export const browserImportEnglish = {
  "browserImport.button": "From this computer's browser…",
  "browserImport.title": "Import a local browser profile",
  "browserImport.why": "Copy bookmarks, history, preferences, site storage and extensions from Chrome, Edge, Brave or Chromium into an existing Fury profile. Cookies and saved passwords are skipped because the source browser uses a different encryption key.",
  "browserImport.loading": "Looking for local browser profiles…",
  "browserImport.retry": "Try again",
  "browserImport.sourceBrowser": "Source browser",
  "browserImport.sourceProfile": "Source profile",
  "browserImport.targetProfile": "Fury profile",
  "browserImport.chooseHint": "Choose the browser profile to copy and an existing Fury profile to receive it.",
  "browserImport.noBrowsers": "No compatible local Chromium profiles were found.",
  "browserImport.noTargets": "Create a Fury profile first. This import fills an existing profile.",
  "browserImport.closeTarget": "Close this Fury profile before importing into it.",
  "browserImport.import": "Import into {name}",
  "browserImport.working": "Importing browser profile…",
  "browserImport.done": "Imported {files} files ({bytes} bytes).",
  "browserImport.skipped": "Skipped {n} encrypted files, including cookies and saved passwords. Use Cookie import for a deliberate cookie export.",
} as const;

export const browserImportRussian: Record<keyof typeof browserImportEnglish, string> = {
  "browserImport.button": "Из браузера на этом компьютере…",
  "browserImport.title": "Импорт локального профиля браузера",
  "browserImport.why": "Скопируйте закладки, историю, настройки, данные сайтов и расширения из Chrome, Edge, Brave или Chromium в существующий профиль Fury. Cookies и сохранённые пароли пропускаются: исходный браузер использует другой ключ шифрования.",
  "browserImport.loading": "Поиск локальных профилей браузера…",
  "browserImport.retry": "Повторить",
  "browserImport.sourceBrowser": "Исходный браузер",
  "browserImport.sourceProfile": "Исходный профиль",
  "browserImport.targetProfile": "Профиль Fury",
  "browserImport.chooseHint": "Выберите профиль браузера для копирования и существующий профиль Fury для данных.",
  "browserImport.noBrowsers": "Совместимые локальные профили Chromium не найдены.",
  "browserImport.noTargets": "Сначала создайте профиль Fury. Импорт заполняет существующий профиль.",
  "browserImport.closeTarget": "Перед импортом закройте этот профиль Fury.",
  "browserImport.import": "Импортировать в {name}",
  "browserImport.working": "Импорт профиля браузера…",
  "browserImport.done": "Импортировано файлов: {files} ({bytes} байт).",
  "browserImport.skipped": "Пропущено зашифрованных файлов: {n}, включая Cookies и сохранённые пароли. Для Cookies используйте отдельный импорт из явно выгруженного файла.",
};

export const browserImportChinese: Record<keyof typeof browserImportEnglish, string> = {
  "browserImport.button": "从本机浏览器导入…",
  "browserImport.title": "导入本机浏览器环境",
  "browserImport.why": "把 Chrome、Edge、Brave 或 Chromium 中的书签、历史记录、偏好设置、站点存储和扩展复制到已有的 Fury 环境。由于源浏览器使用不同的系统加密密钥，Cookie 和已保存的密码会跳过。",
  "browserImport.loading": "正在查找本机浏览器环境…",
  "browserImport.retry": "重试",
  "browserImport.sourceBrowser": "源浏览器",
  "browserImport.sourceProfile": "源环境",
  "browserImport.targetProfile": "Fury 环境",
  "browserImport.chooseHint": "选择要复制的浏览器环境，以及接收数据的已有 Fury 环境。",
  "browserImport.noBrowsers": "没有找到可导入的本机 Chromium 浏览器环境。",
  "browserImport.noTargets": "请先创建一个 Fury 环境。导入会填充已有环境。",
  "browserImport.closeTarget": "请先关闭这个 Fury 环境，再导入到其中。",
  "browserImport.import": "导入到 {name}",
  "browserImport.working": "正在导入浏览器环境…",
  "browserImport.done": "已导入 {files} 个文件（{bytes} 字节）。",
  "browserImport.skipped": "已跳过 {n} 个加密文件，包括 Cookie 和已保存的密码。如需迁移 Cookie，请使用 Cookie 导入功能进行明确导出。",
};
