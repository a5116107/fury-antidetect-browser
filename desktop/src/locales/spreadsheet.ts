// SPDX-License-Identifier: AGPL-3.0-or-later
export const spreadsheetEnglish = {
  "csv.fileFormats": "CSV, TSV and TXT keep their existing import flow. XLSX up to 4 MiB is parsed on this computer. Choose one visible sheet; sheets are never merged. Formulas, macros and external links are not imported; save values first.",
  "csv.sheet": "Worksheet",
  "csv.editSource": "Edit source values (contains login data)",
  "csv.workbookBusy": "Another workbook is still being read on this computer. Your input is retained; choose the file again when it finishes.",
  "csv.readingFile": "Reading the file on this computer…",
  "csv.workbookInvalid": "This file is not a readable XLSX workbook. Keep the current input and choose an unencrypted .xlsx file without macros or external links.",
  "csv.workbookLimit": "This workbook exceeds the import limits: 4 MiB compressed, 32 MiB expanded, 20 sheets, and 10,000 rows / 64 columns / 100,000 cells per sheet. Split it into smaller files.",
  "csv.workbookFormula": "This workbook contains formulas. Save or paste the calculated cells as values, then choose the file again. Nothing was imported.",
  "csv.fileFailed": "The file could not be read. Your previous input is retained; choose the file again.",
  "csv.xlsxDesktop": "Open this workbook in the Fury desktop application for local XLSX parsing. CSV and pasted text remain available here.",
} as const;
export const spreadsheetChinese: Record<keyof typeof spreadsheetEnglish, string> = {
  "csv.fileFormats": "CSV、TSV 和 TXT 保持原有导入方式。XLSX 最大 4 MiB 且仅在本机解析，一次选择一个可见工作表，不合并其他表。公式、宏和外链不导入，请先保存为单元格值。",
  "csv.sheet": "工作表",
  "csv.editSource": "编辑原始单元格值（含登录信息）",
  "csv.workbookBusy": "本机仍在读取另一个工作簿。此前输入已保留，请稍后重新选择文件。",
  "csv.readingFile": "正在本机读取文件…",
  "csv.workbookInvalid": "此文件不是可读取的 XLSX 工作簿。此前输入已保留，请选择未加密、不含宏或外链的 .xlsx 文件。",
  "csv.workbookLimit": "工作簿超过导入限制：压缩文件 4 MiB、解压总量 32 MiB、20 个工作表，每表最多 10000 行、64 列、100000 格。请拆分文件后重试。",
  "csv.workbookFormula": "工作簿包含公式。请先将计算结果粘贴或保存为单元格值，再重新选择文件；本次未导入。",
  "csv.fileFailed": "读取文件失败，此前输入已保留。请重新选择文件。",
  "csv.xlsxDesktop": "请在 Fury 桌面应用中打开工作簿以进行本地 XLSX 解析；当前页面仍支持 CSV 和粘贴文本。",
};
