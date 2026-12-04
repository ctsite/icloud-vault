-- Nobody gives themself access to an account any more, administrators
-- included. Access an administrator gave themself is taken back: viewer
-- rows they granted to themselves (the grant written to the audit log as
-- `access.self_grant` in the same moment), and the files a viewer let
-- themself see when that is still the last word on them. Owners are kept,
-- and so is an owner before who stayed a viewer after an owner change.
-- Each removal is written to the audit log as done by the system.

CREATE TEMP TABLE self_granted AS
SELECT g.account_id, g.user_id, 'viewer' AS what
FROM account_access g
WHERE g.role = 'viewer' AND g.granted_by = g.user_id
  AND EXISTS (
      SELECT 1 FROM audit_log a
      WHERE a.action = 'access.self_grant' AND a.account_id = g.account_id
        AND a.target_type = 'user' AND a.target_id = g.user_id
        AND a.actor_user_id = g.user_id AND a.at = g.granted_at
  );

INSERT INTO self_granted (account_id, user_id, what)
SELECT g.account_id, g.user_id, 'files'
FROM account_access g
WHERE g.role = 'viewer' AND g.files = 1
  AND NOT EXISTS (SELECT 1 FROM self_granted s
                  WHERE s.account_id = g.account_id AND s.user_id = g.user_id)
  AND (
      SELECT a.action = 'access.self_grant' AND a.actor_user_id = g.user_id
             AND json_extract(a.detail, '$.files') = 1
      FROM audit_log a
      WHERE a.account_id = g.account_id
        AND ((a.target_type = 'user' AND a.target_id = g.user_id
              AND a.action IN ('access.self_grant', 'access.grant',
                               'access.files_grant', 'access.files_revoke'))
             OR (a.action = 'account.owner_change'
                 AND json_extract(a.detail, '$.previousOwnerId') = g.user_id))
      ORDER BY a.id DESC
      LIMIT 1
  );

INSERT INTO audit_log (at, actor_user_id, actor_token_id, actor_name, action, target_type,
                       target_id, account_id, ip, detail)
SELECT CAST(strftime('%s', 'now') AS INTEGER) * 1000, NULL, NULL, 'system',
       CASE s.what WHEN 'viewer' THEN 'access.revoke' ELSE 'access.files_revoke' END,
       'user', s.user_id, s.account_id, NULL,
       CASE s.what
           WHEN 'viewer' THEN json_object('targetName', u.username, 'reason', 'self_grant')
           ELSE json_object('targetName', u.username, 'role', 'viewer', 'files', json('false'),
                            'reason', 'self_grant')
       END
FROM self_granted s JOIN users u ON u.id = s.user_id
ORDER BY s.account_id, s.user_id;

DELETE FROM account_access
WHERE role = 'viewer'
  AND EXISTS (SELECT 1 FROM self_granted s
              WHERE s.what = 'viewer' AND s.account_id = account_access.account_id
                AND s.user_id = account_access.user_id);

UPDATE account_access SET files = 0
WHERE role = 'viewer'
  AND EXISTS (SELECT 1 FROM self_granted s
              WHERE s.what = 'files' AND s.account_id = account_access.account_id
                AND s.user_id = account_access.user_id);

DROP TABLE self_granted;
