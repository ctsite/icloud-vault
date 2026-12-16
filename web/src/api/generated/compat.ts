/**
 * Type-level check that the website's own types (types.ts) accept what the
 * server sends and that the server accepts what the website sends. A
 * mismatch is a type error here, so `npm run typecheck` catches it when the
 * generated types change. Optional server fields are read as present (the
 * server writes `null` for them).
 */
import type * as Server from './server'

import type * as Albums from '@/api/model/albums'
import type * as Files from '@/api/model/files'
import type * as FreeSpace from '@/api/model/free-space'
import type * as Library from '@/api/model/library'
import type * as Shared from '@/api/model/shared-albums'
import type * as Trash from '@/api/model/trash'
import type * as Viewer from '@/api/model/viewer'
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
  // users list is checked through its items. The backend will rename one;
  // until that lands this stays as it is.
  userList: Fits<{ items: Server.UserListItem[] }, Web.UserList>
  viewerCandidates: Fits<Server.UserList, Web.ViewerCandidates>
  accountList: Fits<Server.AccountList, Web.AccountList>
  accountDetail: Fits<Server.AccountDetail, Web.AccountDetail>
  syncRunList: Fits<Server.SyncRunList, Web.SyncRunList>
  syncFailureList: Fits<Server.SyncFailureList, Web.SyncFailureList>
  removalPreview: Fits<Server.RemovalPreview, Web.RemovalPreview>
  removalResult: Fits<Server.RemovalResult, Web.RemovalResult>
  // The vault summary's trashDays is an addition the server does not send yet.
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
  packageNetwork: Fits<Server.PackageNetwork, Web.PackageNetwork>
  portCheck: Fits<Server.PortCheck, Web.PortCheck>
  portChange: Fits<Server.PortChange, Web.PortChange>
  sessionList: Fits<Server.SessionList, Web.SessionList>
  appleSession: Fits<Server.AppleSessionView, Web.AppleSession>
  // `reason` is described as a free object (it is a Message with a code).
  linkContext: Fits<Omit<Server.LinkContext, 'reason'>, Omit<Web.LinkContext, 'reason'>>
  layoutPreview: Fits<Server.LayoutPreview, Web.LayoutPreview>
  updateStatus: Fits<Server.UpdateStatus, Web.UpdateStatus>
  upgrade: Fits<Server.UpgradeAnswer, Web.UpgradeView>
  upgradeLog: Fits<Server.UpgradeLog, Web.UpgradeLog>
  // The photo library (docs/api/library.md, albums.md, viewer.md, trash.md).
  assetPage: Fits<Server.AssetPage, Library.AssetPage>
  bucketList: Fits<Server.BucketList, Library.BucketList>
  assetDetail: Fits<Server.AssetDetailView, Viewer.AssetDetail>
  albumList: Fits<Server.AlbumList, Albums.AlbumList>
  album: Fits<Server.AlbumSummaryView, Albums.AlbumSummary>
  // `smart` is described as a free object (its values are counts by name).
  libraryCounts: Fits<Omit<Server.LibraryCounts, 'smart'>, Omit<Albums.LibraryCounts, 'smart'>>
  listFacets: Fits<Server.ListFacets, Albums.ListFacets>
  searchSuggestions: Fits<Server.SearchSuggestions, Albums.SearchSuggestions>
  searchOptions: Fits<Server.SearchOptions, Albums.SearchOptions>
  downloadEstimate: Fits<Server.DownloadEstimate, Library.DownloadEstimate>
  downloadTicket: Fits<Server.DownloadTicket, Library.DownloadTicket>
  removeResult: Fits<Server.RemoveResult, Library.RemoveResult>
  restoreResult: Fits<Server.RestoreResult, Trash.RestoreResult>
  purgeResult: Fits<Server.PurgeResult, Trash.PurgeResult>
  // Integrations, notification channels and passkey notices.
  passwordChanged: Fits<Server.PasswordChanged, Web.PasswordChanged>
  myChannels: Fits<Server.MyChannelList, Web.NotificationChannelList>
  channelConfigs: Fits<
    Omit<Server.ChannelConfig, 'settings' | 'lastDelivery'>,
    Omit<Web.ChannelConfig, 'settings' | 'lastDelivery'>
  >
  apiTokens: Fits<Server.ApiTokenList, Web.ApiTokenList>
  createdToken: Fits<Server.CreatedToken, Web.CreatedToken>
  webhooks: Fits<Server.WebhookList, Web.WebhookList>
  createdWebhook: Fits<Server.CreatedWebhook, Web.CreatedWebhook>
  // Freeing iCloud storage (docs/api/free-space.md).
  freeSpaceLimits: Fits<Server.LimitsView, FreeSpace.FreeSpaceLimits>
  candidatePage: Fits<Server.CandidatePage, FreeSpace.CandidatePage>
  freeSpacePlan: Fits<Server.Plan, FreeSpace.FreeSpacePlan>
  freeSpaceRun: Fits<Server.RunView, FreeSpace.FreeSpaceRun>
  freeSpaceRuns: Fits<Server.RunList, FreeSpace.FreeSpaceRunList>
  deliveries: Fits<Server.WebhookDeliveryList, Web.DeliveryList>
  channelDeliveries: Fits<Server.ChannelDeliveryList, Web.ChannelDeliveryList>
  // Files, the backup of iCloud Drive (docs/api/files.md).
  fileLocations: Fits<Server.LocationsView, Files.FileLocations>
  folderPage: Fits<Server.FolderPageView, Files.FolderPage>
  fileDetail: Fits<Server.FileDetailView, Files.FileDetail>
  fileText: Fits<Server.TextView, Files.FileText>
  zipEstimate: Fits<Server.ZipEstimateView, Files.ZipEstimate>
  zipStart: Fits<Server.ZipTicketView, Files.ZipStart>
  fileRemovePreview: Fits<Server.RemovePreviewView, Files.FileRemovePreview>
  fileRemoveResult: Fits<Server.RemoveResultView, Files.FileRemoveResult>
  fileRestoreResult: Fits<Server.RestoredView, Files.FileRestoreResult>
  filePurgeResult: Fits<Server.PurgedView, Files.FilePurgeResult>
  fileTrashPage: Fits<Server.TrashPageView, Files.FileTrashPage>
  fileLeftPage: Fits<Server.LeftPageView, Files.FileLeftPage>
  fileSearchPage: Fits<Server.SearchPageView, Files.FileSearchPage>
  filesSettings: Fits<Server.FilesSettingsView, Files.FilesSettings>
  // iCloud's shared albums (docs/api/shared-albums.md).
  sharedAlbumList: Fits<Server.SharedAlbumList, Shared.SharedAlbumList>
  sharedAlbumDetail: Fits<Server.SharedAlbumDetailView, Shared.SharedAlbumDetail>
  sharedAlbumItem: Fits<Server.SharedAlbumItemView, Shared.SharedAlbumItem>
  sharedRemoveResult: Fits<Server.SharedRemoveResult, Shared.SharedRemoveResult>
  sharedHeldResult: Fits<Server.SharedAlbumHeldResult, Shared.SharedHeldResult>
  sharedAlbumsSettings: Fits<Server.SharedAlbumsSettingsView, Shared.SharedAlbumsSettings>
  filesEstimate: Fits<Server.FilesEstimateView, Files.FilesEstimate>
  // The storage overview with photos and files apart (docs/api/overview.md).
  storage: Fits<Server.StorageSummary, Web.StorageSummary>
  // Backup health (docs/api/accounts.md).
  unrecoverableList: Fits<Server.UnrecoverableList, Web.UnrecoverableList>
  recheckResult: Fits<Server.RecheckResult, Web.RecheckResult>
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
  removalPreview: true,
  removalResult: true,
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
  packageNetwork: true,
  portCheck: true,
  portChange: true,
  sessionList: true,
  appleSession: true,
  linkContext: true,
  layoutPreview: true,
  updateStatus: true,
  upgrade: true,
  upgradeLog: true,
  assetPage: true,
  bucketList: true,
  assetDetail: true,
  albumList: true,
  album: true,
  libraryCounts: true,
  listFacets: true,
  searchSuggestions: true,
  searchOptions: true,
  downloadEstimate: true,
  downloadTicket: true,
  removeResult: true,
  restoreResult: true,
  purgeResult: true,
  passwordChanged: true,
  myChannels: true,
  channelConfigs: true,
  apiTokens: true,
  createdToken: true,
  webhooks: true,
  createdWebhook: true,
  freeSpaceLimits: true,
  candidatePage: true,
  freeSpacePlan: true,
  freeSpaceRun: true,
  freeSpaceRuns: true,
  deliveries: true,
  channelDeliveries: true,
  fileLocations: true,
  folderPage: true,
  fileDetail: true,
  fileText: true,
  zipEstimate: true,
  zipStart: true,
  fileRemovePreview: true,
  fileRemoveResult: true,
  fileRestoreResult: true,
  filePurgeResult: true,
  fileTrashPage: true,
  fileLeftPage: true,
  fileSearchPage: true,
  filesSettings: true,
  sharedAlbumList: true,
  sharedAlbumDetail: true,
  sharedAlbumItem: true,
  sharedRemoveResult: true,
  sharedHeldResult: true,
  sharedAlbumsSettings: true,
  filesEstimate: true,
  storage: true,
  unrecoverableList: true,
  recheckResult: true,
}

// What the website sends, as the server reads it.
export const requests: {
  idList: Fits<Library.IdList, Server.IdList>
  downloadRequest: Fits<Library.DownloadRequest, Server.DownloadRequest>
  estimateRequest: Fits<Library.IdList, Server.EstimateRequest>
  emptyTrash: Fits<Library.EmptyTrashRequest, Server.EmptyTrash>
  startFreeSpaceRun: Fits<FreeSpace.StartFreeSpaceRun, Server.StartRun>
  signIn: Fits<Web.SignInRequest, Server.SignInRequest>
  totp: Fits<Web.TotpRequest, Server.TotpRequest>
  setupCode: Fits<Web.SetupCodeRequest, Server.SetupCodeRequest>
  createAdmin: Fits<Web.CreateFirstAdminRequest, Server.CreateFirstAdminRequest>
  changePassword: Fits<Web.ChangePasswordRequest, Server.ChangePasswordRequest>
  totpEnable: Fits<Web.TotpEnableRequest, Server.TotpEnableRequest>
  password: Fits<Web.PasswordConfirmation, Server.Confirmation>
  confirmation: Fits<Web.Confirmation, Server.Confirmation>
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
  accountUpdate: Fits<Web.AccountUpdate, Server.AccountChange>
  ownerChange: Fits<Web.OwnerChange, Server.OwnerChange>
  removeAccount: Fits<Web.RemoveAccountRequest, Server.RemoveAccount>
  retryFailures: Fits<Web.RetryFailuresRequest, Server.RetryRequest>
  layoutPreview: Fits<Web.LayoutPreviewRequest, Server.LayoutPreviewRequest>
  filesUpdate: Fits<Files.FilesUpdate, Server.FilesUpdateRequest>
} = {
  idList: true,
  downloadRequest: true,
  estimateRequest: true,
  emptyTrash: true,
  startFreeSpaceRun: true,
  signIn: true,
  totp: true,
  setupCode: true,
  createAdmin: true,
  changePassword: true,
  totpEnable: true,
  password: true,
  confirmation: true,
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
  accountUpdate: true,
  ownerChange: true,
  removeAccount: true,
  retryFailures: true,
  layoutPreview: true,
  filesUpdate: true,
}
