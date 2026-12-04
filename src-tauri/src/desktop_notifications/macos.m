#import <AppKit/AppKit.h>
#import <UserNotifications/UserNotifications.h>
#include <stdbool.h>
#include <stdint.h>

typedef void (*PepoNotificationCallback)(void *context, int32_t result);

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
    if (@available(macOS 11.0, *)) {
        UNNotificationPresentationOptions options = UNNotificationPresentationOptionList;
        if (showBanner) {
            options |= UNNotificationPresentationOptionBanner;
        }
        complete(options);
    } else {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        complete(UNNotificationPresentationOptionAlert);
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

void pepo_macos_notifications_permission(bool request, void *context, PepoNotificationCallback callback) {
    if (@available(macOS 10.14, *)) {
        @autoreleasepool {
            UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
            [center getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *settings) {
                PepoNotificationPermission permission = evaluateSettings(settings);
                if (!request || permission != PepoNotificationsPermissionNeeded) {
                    callback(context, permission);
                    return;
                }

                [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert
                                       completionHandler:^(BOOL granted, NSError *error) {
                    if (error != nil) {
                        NSLog(@"Pepo notification authorization failed (%@, %ld).",
                              error.domain, (long)error.code);
                        callback(context, PepoNotificationsFailed);
                    } else if (!granted) {
                        callback(context, PepoNotificationsBlocked);
                    } else {
                        [center getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *updated) {
                            callback(context, evaluateSettings(updated));
                        }];
                    }
                }];
            }];
        }
    } else {
        callback(context, PepoNotificationsFailed);
    }
}

void pepo_macos_notifications_send(const uint8_t *title, size_t titleLength,
                                  const uint8_t *body, size_t bodyLength, bool showBanner,
                                  void *context, PepoNotificationCallback callback) {
    if (@available(macOS 10.14, *)) {
        @autoreleasepool {
            UNMutableNotificationContent *content = [UNMutableNotificationContent new];
            content.title = [[NSString alloc] initWithBytes:title length:titleLength encoding:NSUTF8StringEncoding];
            content.body = [[NSString alloc] initWithBytes:body length:bodyLength encoding:NSUTF8StringEncoding];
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
