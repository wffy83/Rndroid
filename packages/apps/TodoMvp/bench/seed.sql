-- SPDX-FileCopyrightText: 2026 wffy@hotmail.com
-- SPDX-License-Identifier: Apache-2.0

WITH RECURSIVE task_number(n) AS (
    VALUES (1)
    UNION ALL SELECT n + 1 FROM task_number WHERE n < 1000
)
INSERT INTO tasks (entryid, title, description, completed)
SELECT printf('todo-mvp%d-%04d', ?1, n),
       printf('%s · %02d/%04d',
              CASE (n * 7 + ?1) % 8
                  WHEN 0 THEN '整理项目交接记录'
                  WHEN 1 THEN 'Review the release plan'
                  WHEN 2 THEN '核对库存和物料明细'
                  WHEN 3 THEN 'Prepare the supplier update'
                  WHEN 4 THEN '汇总巡检结果'
                  WHEN 5 THEN 'Update the installation checklist'
                  WHEN 6 THEN '跟进采购审批'
                  ELSE 'Verify the completed assignments'
              END, ?1, n),
       printf('Workspace %02d, task %04d. %s%s', ?1, n,
              CASE (n * 11 + ?1) % 4
                  WHEN 0 THEN 'Record the outstanding questions before the next meeting. '
                  WHEN 1 THEN '请确认负责人员和交付日期。 '
                  WHEN 2 THEN 'Keep the earlier revision and attach the updated checklist. '
                  ELSE '请按地点和时间顺序补充进度。 '
              END, printf('%.*c', 32 + (n * 29 + ?1 * 43) % 720, '.')),
       (n * 3 + ?1) % 4 = 0
FROM task_number
