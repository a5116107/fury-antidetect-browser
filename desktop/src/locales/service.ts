// SPDX-License-Identifier: AGPL-3.0-or-later
export const serviceEnglish = {
  "app.serviceRecovering": "Reconnecting to the local service. Fury restores it automatically and refreshes your environments; your saved data is kept.",
  "err.agentDown": "The local service is reconnecting automatically. Your saved environments are kept; the list refreshes when the connection returns.",
};

export const serviceChinese: Record<keyof typeof serviceEnglish,string> = {
  "app.serviceRecovering": "正在恢复本地服务，连接恢复后会自动刷新环境。已保存的数据会保留，无需手动启动服务。",
  "err.agentDown": "本地服务正在自动恢复，已保存的环境会保留，连接恢复后列表将自动刷新。",
};

export const serviceRussian: Record<keyof typeof serviceEnglish,string> = {
  "app.serviceRecovering": "Восстанавливается подключение к локальной службе. Fury запускает её автоматически и обновляет окружения; сохранённые данные остаются.",
  "err.agentDown": "Локальная служба восстанавливается автоматически. Сохранённые окружения остаются; список обновится после подключения.",
};
