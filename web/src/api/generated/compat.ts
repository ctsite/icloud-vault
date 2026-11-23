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
  userList: Fits<Server.UserList, Web.UserList>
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
}
