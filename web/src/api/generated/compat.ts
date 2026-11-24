/**
 * Type-level check that the website's own types (types.ts) accept what the
 * server sends and that the server accepts what the website sends. A
 * mismatch is a type error here, so `npm run typecheck` catches it when the
 * generated types change. Optional server fields are read as present (the
 * server writes `null` for them).
 */
import type * as Server from './server'

import type * as Web from '@/api/types'

/** Optional server fields are always written (as null when empty). */
type Present<T> = T extends readonly (infer U)[]
  ? Present<U>[]
  : T extends object
    ? { [K in keyof T]-?: Present<Exclude<T[K], undefined>> }
    : T
/**
 * The website's types with their word enums widened to `string`: the server
 * documents enums as strings, so only names, nesting and base types are
 * compared.
 */
type Widen<T> = T extends string
  ? string
  : T extends number
    ? number
    : T extends boolean
      ? boolean
      : T extends readonly (infer U)[]
        ? Widen<U>[]
        : T extends object
          ? { [K in keyof T]: Widen<T[K]> }
          : T
/** Fails to compile unless `From` can be used where `To` is expected. */
type Fits<From, To> = [Present<From>] extends [Widen<To>] ? true : false

// What the server sends, as the website reads it.
export const responses: {
  session: Fits<Server.SessionView, Web.Session>
  currentUser: Fits<Server.CurrentUser, Web.CurrentUser>
  notificationList: Fits<Server.NotificationList, Web.NotificationList>
  attention: Fits<Server.Attention, Web.Attention>
  problem: Fits<Server.Problem, Web.Problem>
  setupStatus: Fits<Server.SetupStatus, Web.SetupStatus>
  totpSetup: Fits<Server.TotpSetup, Web.TotpSetup>
  recoveryCodes: Fits<Server.RecoveryCodes, Web.RecoveryCodes>
  preferences: Fits<Server.Preferences, Web.Preferences>
  // The server has two schemas named UserList (the users list and the
  // viewer candidates) and its description keeps only the second, so the
  // users list is checked through its items.
  userList: Fits<{ items: Server.UserListItem[] }, Web.UserList>
  viewerCandidates: Fits<Server.UserList, Web.ViewerCandidates>
  // Known differences, where the server is looser than the website's
  // contract (raised with the backend): an account's owner may be null, a
  // backup folder's free space may be unknown (null), and a failure may
  // have no file name. The vault summary's trashDays is an addition the
  // server does not send yet. Only these are left out, so any other drift
  // still fails here.
  accountList: Fits<
    { items: Omit<Server.AccountSummary, 'owner'>[] },
    { items: Omit<Web.AccountSummary, 'owner'>[] }
  >
  accountDetail: Fits<
    Omit<Server.AccountDetail, 'owner' | 'backupFolder'>,
    Omit<Web.AccountDetail, 'owner' | 'backupFolder'>
  >
  syncRunList: Fits<Server.SyncRunList, Web.SyncRunList>
  syncFailureList: Fits<
    { items: Omit<Server.SyncFailureList['items'][number], 'fileName'>[] },
    { items: Omit<Web.SyncFailure, 'fileName'>[] }
  >
  vaultSummary: Fits<Server.VaultSummary, Omit<Web.VaultSummary, 'trashDays'>>
  userDetail: Fits<Server.UserDetail, Web.UserDetail>
  userView: Fits<Server.UserView, Web.UserView>
  createdUser: Fits<Server.CreatedUser, Web.CreatedUser>
  passwordResetResult: Fits<Server.PasswordResetResult, Web.PasswordResetResult>
  count: Fits<Server.Count, Web.Count>
  superAdmin: Fits<Server.SuperAdminView, Web.SuperAdminView>
  siteRules: Fits<Server.InstanceSettings, Web.SiteRules>
  auditPage: Fits<Server.AuditPage, Web.AuditPage>
  instanceInfo: Fits<Server.InstanceInfo, Web.InstanceInfo>
  instanceSettings: Fits<Server.InstanceSettings, Web.InstanceSettings>
  networkView: Fits<Server.NetworkView, Web.NetworkView>
  certificateInfo: Fits<Server.CertificateInfo, Web.CertificateInfo>
  sessionList: Fits<Server.SessionList, Web.SessionList>
  appleSession: Fits<Server.AppleSessionView, Web.AppleSession>
  // `reason` is described as a free object (it is a Message with a code).
  linkContext: Fits<Omit<Server.LinkContext, 'reason'>, Omit<Web.LinkContext, 'reason'>>
} = {
  session: true,
  currentUser: true,
  notificationList: true,
  attention: true,
  problem: true,
  setupStatus: true,
  totpSetup: true,
  recoveryCodes: true,
  preferences: true,
  userList: true,
  viewerCandidates: true,
  accountList: true,
  accountDetail: true,
  syncRunList: true,
  syncFailureList: true,
  vaultSummary: true,
  userDetail: true,
  userView: true,
  createdUser: true,
  passwordResetResult: true,
  count: true,
  superAdmin: true,
  siteRules: true,
  auditPage: true,
  instanceInfo: true,
  instanceSettings: true,
  networkView: true,
  certificateInfo: true,
  sessionList: true,
  appleSession: true,
  linkContext: true,
}

// What the website sends, as the server reads it.
export const requests: {
  signIn: Fits<Web.SignInRequest, Server.SignInRequest>
  totp: Fits<Web.TotpRequest, Server.TotpRequest>
  setupCode: Fits<Web.SetupCodeRequest, Server.SetupCodeRequest>
  createAdmin: Fits<Web.CreateFirstAdminRequest, Server.CreateFirstAdminRequest>
  changePassword: Fits<Web.ChangePasswordRequest, Server.ChangePasswordRequest>
  totpEnable: Fits<Web.TotpEnableRequest, Server.TotpEnableRequest>
  password: Fits<Web.PasswordConfirmation, Server.PasswordConfirmation>
  newUser: Fits<Web.NewUserRequest, Server.NewUserRequest>
  userUpdate: Fits<Web.UserUpdate, Server.UserUpdate>
  passwordReset: Fits<Web.PasswordReset, Server.PasswordReset>
  transfer: Fits<Web.TransferRequest, Server.TransferRequest>
  settingsUpdate: Fits<Web.InstanceSettingsUpdate, Server.InstanceSettingsUpdate>
  networkSettings: Fits<Web.NetworkSettings, Server.NetworkSettings>
  certificateCheck: Fits<Web.CertificateCheck, Server.CertificateCheck>
  notificationPreferences: Fits<Web.NotificationPreferencesUpdate, Server.PreferencesUpdate>
  startLink: Fits<Web.StartLinkRequest, Server.StartLink>
  signInAgain: Fits<Web.SignInAgainRequest, Server.SignInAgain>
  newAccount: Fits<Web.NewAccountRequest, Server.NewAccountRequest>
} = {
  signIn: true,
  totp: true,
  setupCode: true,
  createAdmin: true,
  changePassword: true,
  totpEnable: true,
  password: true,
  newUser: true,
  userUpdate: true,
  passwordReset: true,
  transfer: true,
  settingsUpdate: true,
  networkSettings: true,
  certificateCheck: true,
  notificationPreferences: true,
  startLink: true,
  signInAgain: true,
  newAccount: true,
}
