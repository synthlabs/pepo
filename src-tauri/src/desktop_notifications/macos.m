#import <AppKit/AppKit.h>
#import <UserNotifications/UserNotifications.h>
#include <stdbool.h>
#include <stdint.h>

typedef void (*PepoNotificationCallback)(void *context, int32_t result);
typedef void (*PepoNotificationPermissionCallback)(void *context, int32_t result, bool soundDisabled);

typedef enum : int32_t {
    PepoNotificationsBlocked,
    PepoNotificationsPermissionNeeded,
    PepoNotificationsAvailable,
    PepoNotificationsQuiet,
    PepoNotificationsFailed,
} PepoNotificationPermission;

API_AVAILABLE(macos(10.14))
@interface PepoNotificationDelegate : NSObject <UNUserNotificationCenterDelegate>
@end

@implementation PepoNotificationDelegate

- (void)userNotificationCenter:(UNUserNotificationCenter *)center
       willPresentNotification:(UNNotification *)notification
         withCompletionHandler:(void (^)(UNNotificationPresentationOptions))complete {
    BOOL showBanner = [notification.request.content.userInfo[@"showBanner"] boolValue];
    BOOL playSound = notification.request.content.sound != nil;
    if (@available(macOS 11.0, *)) {
        UNNotificationPresentationOptions options = UNNotificationPresentationOptionList;
        if (showBanner) {
            options |= UNNotificationPresentationOptionBanner;
        }
        if (playSound) {
            options |= UNNotificationPresentationOptionSound;
        }
        complete(options);
    } else {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        UNNotificationPresentationOptions options = UNNotificationPresentationOptionAlert;
        if (playSound) {
            options |= UNNotificationPresentationOptionSound;
        }
        complete(options);
#pragma clang diagnostic pop
    }
}

@end

bool pepo_macos_notifications_available(void) {
    if (@available(macOS 10.14, *)) {
        return [NSBundle.mainBundle.bundleURL.pathExtension isEqualToString:@"app"] &&
            NSBundle.mainBundle.bundleIdentifier.length > 0;
    }
    return false;
}

void pepo_macos_notifications_init(void) {
    if (@available(macOS 10.14, *)) {
        static PepoNotificationDelegate *delegate;
        delegate = [PepoNotificationDelegate new];
        UNUserNotificationCenter.currentNotificationCenter.delegate = delegate;
    }
}

API_AVAILABLE(macos(10.14))
static PepoNotificationPermission evaluateSettings(UNNotificationSettings *settings) {
    if (settings.authorizationStatus == UNAuthorizationStatusNotDetermined) {
        return PepoNotificationsPermissionNeeded;
    }
    if (settings.authorizationStatus == UNAuthorizationStatusDenied) {
        return PepoNotificationsBlocked;
    }
    if (settings.alertSetting == UNNotificationSettingEnabled && settings.alertStyle != UNAlertStyleNone) {
        return PepoNotificationsAvailable;
    }
    if (settings.notificationCenterSetting == UNNotificationSettingEnabled) {
        return PepoNotificationsQuiet;
    }
    return PepoNotificationsBlocked;
}

API_AVAILABLE(macos(10.14))
static bool isSoundDisabled(UNNotificationSettings *settings, PepoNotificationPermission permission) {
    if (permission != PepoNotificationsAvailable && permission != PepoNotificationsQuiet) {
        return false;
    }
    return settings.soundSetting != UNNotificationSettingEnabled;
}

void pepo_macos_notifications_permission(bool request, void *context,
                                         PepoNotificationPermissionCallback callback) {
    if (@available(macOS 10.14, *)) {
        @autoreleasepool {
            UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
            [center getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *settings) {
                PepoNotificationPermission permission = evaluateSettings(settings);
                BOOL needsInitialAuth = request && permission == PepoNotificationsPermissionNeeded;
                BOOL needsSoundUpgrade =
                    settings.authorizationStatus == UNAuthorizationStatusAuthorized &&
                    settings.soundSetting == UNNotificationSettingNotSupported;
                if (!needsInitialAuth && !needsSoundUpgrade) {
                    callback(context, permission, isSoundDisabled(settings, permission));
                    return;
                }

                UNAuthorizationOptions options =
                    UNAuthorizationOptionAlert | UNAuthorizationOptionSound;
                [center requestAuthorizationWithOptions:options
                                       completionHandler:^(BOOL granted, NSError *error) {
                    if (error != nil) {
                        NSLog(@"Pepo notification authorization failed (%@, %ld).",
                              error.domain, (long)error.code);
                        if (needsInitialAuth) {
                            callback(context, PepoNotificationsFailed, false);
                        } else {
                            callback(context, permission, isSoundDisabled(settings, permission));
                        }
                    } else if (!granted) {
                        if (needsInitialAuth) {
                            callback(context, PepoNotificationsBlocked, false);
                        } else {
                            callback(context, permission, isSoundDisabled(settings, permission));
                        }
                    } else {
                        [center getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *updated) {
                            PepoNotificationPermission next = evaluateSettings(updated);
                            callback(context, next, isSoundDisabled(updated, next));
                        }];
                    }
                }];
            }];
        }
    } else {
        callback(context, PepoNotificationsFailed, false);
    }
}

void pepo_macos_notifications_send(const uint8_t *title, size_t titleLength,
                                  const uint8_t *body, size_t bodyLength, bool showBanner,
                                  bool playSound, void *context, PepoNotificationCallback callback) {
    if (@available(macOS 10.14, *)) {
        @autoreleasepool {
            UNMutableNotificationContent *content = [UNMutableNotificationContent new];
            content.title = [[NSString alloc] initWithBytes:title length:titleLength encoding:NSUTF8StringEncoding];
            content.body = [[NSString alloc] initWithBytes:body length:bodyLength encoding:NSUTF8StringEncoding];
            if (playSound) {
                content.sound = [UNNotificationSound defaultSound];
            }
            content.userInfo = @{@"showBanner": @(showBanner)};
            UNNotificationRequest *request = [UNNotificationRequest requestWithIdentifier:NSUUID.UUID.UUIDString
                                                                                 content:content
                                                                                 trigger:nil];
            [UNUserNotificationCenter.currentNotificationCenter addNotificationRequest:request
                                                                withCompletionHandler:^(NSError *error) {
                if (error != nil) {
                    NSLog(@"Pepo notification submission failed (%@, %ld).",
                          error.domain, (long)error.code);
                }
                callback(context, error == nil ? 0 : 1);
            }];
        }
    } else {
        callback(context, 1);
    }
}

bool pepo_macos_open_notification_settings(void) {
    NSString *pane = @"com.apple.preference.notifications";
    if (@available(macOS 13.0, *)) {
        pane = @"com.apple.Notifications-Settings.extension";
    }
    NSString *url = [@"x-apple.systempreferences:" stringByAppendingString:pane];
    return [NSWorkspace.sharedWorkspace openURL:[NSURL URLWithString:url]];
}

void pepo_macos_play_notification_sound(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        NSBeep();
    });
}
