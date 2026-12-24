-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Monotonic team-data generation and a durable cross-device reset barrier.
-- The barrier is on profiles rather than actor-scoped operation records so
-- every member and every old client observes it under RLS.
ALTER TABLE profiles ADD COLUMN data_epoch BIGINT NOT NULL DEFAULT 0;
ALTER TABLE profiles ADD COLUMN reset_phase TEXT NOT NULL DEFAULT 'ready'
    CHECK (reset_phase IN ('ready', 'erasing'));
