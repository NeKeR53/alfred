// Les commandes de l'ordinateur sous macOS (AP-175). Compilé avec ARC.
#import <AppKit/AppKit.h>
#import <CoreAudio/CoreAudio.h>
#import <CoreGraphics/CoreGraphics.h>
#import <EventKit/EventKit.h>
#import <IOKit/ps/IOPSKeys.h>
#import <IOKit/ps/IOPowerSources.h>
#include <dlfcn.h>

static char *json_of(id value) {
    NSData *data = [NSJSONSerialization dataWithJSONObject:value options:0 error:nil];
    if (!data) return NULL;
    return strndup(data.bytes, data.length);
}

void alfred_desk_free(char *text) { free(text); }

// ---- Son ----

static AudioObjectID default_output(void) {
    AudioObjectPropertyAddress address = {kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyScopeGlobal, 0};
    AudioObjectID device = kAudioObjectUnknown;
    UInt32 size = sizeof(device);
    AudioObjectGetPropertyData(kAudioObjectSystemObject, &address, 0, NULL, &size, &device);
    return device;
}

// Le volume « virtuel » que règle le clavier.
static const AudioObjectPropertySelector kVirtualMainVolume = 'vmvc';

// 0 : fait. 1 : aucune sortie. 2 : la sortie ne se règle pas.
static int output_value(AudioObjectPropertySelector selector, void *value, bool write) {
    AudioObjectID device = default_output();
    if (device == kAudioObjectUnknown) return 1;
    AudioObjectPropertyAddress address = {selector, kAudioDevicePropertyScopeOutput, 0};
    if (!AudioObjectHasProperty(device, &address)) return 2;
    UInt32 size = 4;
    if (write) {
        Boolean settable = false;
        if (AudioObjectIsPropertySettable(device, &address, &settable) != noErr || !settable) return 2;
        return AudioObjectSetPropertyData(device, &address, 0, NULL, size, value) == noErr ? 0 : 2;
    }
    return AudioObjectGetPropertyData(device, &address, 0, NULL, &size, value) == noErr ? 0 : 2;
}

int alfred_desk_sound(float *level, int *muted) {
    int code = output_value(kVirtualMainVolume, level, false);
    UInt32 mute = 0;
    // Une sortie sans coupure reste lisible.
    if (code == 0 && output_value(kAudioDevicePropertyMute, &mute, false) != 0) mute = 0;
    *muted = (int)mute;
    return code;
}

int alfred_desk_set_level(float level) { return output_value(kVirtualMainVolume, &level, true); }

int alfred_desk_set_muted(int muted) {
    UInt32 mute = muted ? 1 : 0;
    return output_value(kAudioDevicePropertyMute, &mute, true);
}

// ---- Musique, verrouillage, luminosité : interfaces privées ----

static void *private_symbol(const char *library, const char *name) {
    void *handle = dlopen(library, RTLD_LAZY);
    return handle ? dlsym(handle, name) : NULL;
}

// 0 : fait. 1 : interface absente. 2 : refusée.
int alfred_desk_media(int command) {
    Boolean (*send)(int, id) = private_symbol("/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote", "MRMediaRemoteSendCommand");
    if (!send) return 1;
    return send(command, nil) ? 0 : 2;
}

int alfred_desk_lock(void) {
    int (*lock)(void) = private_symbol("/System/Library/PrivateFrameworks/login.framework/login", "SACLockScreenImmediate");
    if (!lock) return 1;
    lock();
    return 0;
}

static CGDirectDisplayID own_display(void) {
    CGDirectDisplayID displays[8];
    uint32_t count = 0;
    if (CGGetOnlineDisplayList(8, displays, &count) == kCGErrorSuccess) {
        for (uint32_t i = 0; i < count; i++) {
            if (CGDisplayIsBuiltin(displays[i])) return displays[i];
        }
    }
    return CGMainDisplayID();
}

#define DISPLAY_SERVICES "/System/Library/PrivateFrameworks/DisplayServices.framework/DisplayServices"

// 0 : fait. 1 : interface absente. 2 : cet écran ne se règle pas.
int alfred_desk_brightness(float *level) {
    int (*get)(CGDirectDisplayID, float *) = private_symbol(DISPLAY_SERVICES, "DisplayServicesGetBrightness");
    if (!get) return 1;
    return get(own_display(), level) == 0 ? 0 : 2;
}

int alfred_desk_set_brightness(float level) {
    int (*set)(CGDirectDisplayID, float) = private_symbol(DISPLAY_SERVICES, "DisplayServicesSetBrightness");
    if (!set) return 1;
    return set(own_display(), level) == 0 ? 0 : 2;
}

// ---- Applications ----

// Le nom de l'application dans les cinq langues, quand elle le traduit.
static NSArray<NSString *> *translated_names(NSString *path) {
    NSMutableOrderedSet<NSString *> *names = [NSMutableOrderedSet orderedSet];
    NSString *resources = [path stringByAppendingPathComponent:@"Contents/Resources"];
    NSDictionary *table = [NSDictionary dictionaryWithContentsOfFile:[resources stringByAppendingPathComponent:@"InfoPlist.loctable"]];
    for (NSString *language in @[ @"fr", @"en", @"es", @"de", @"it" ]) {
        NSDictionary *strings = table[language];
        if (![strings isKindOfClass:[NSDictionary class]]) {
            NSString *file = [NSString stringWithFormat:@"%@.lproj/InfoPlist.strings", language];
            strings = [NSDictionary dictionaryWithContentsOfFile:[resources stringByAppendingPathComponent:file]];
        }
        for (NSString *key in @[ @"CFBundleDisplayName", @"CFBundleName" ]) {
            NSString *name = strings[key];
            if ([name isKindOfClass:[NSString class]] && name.length) [names addObject:name];
        }
    }
    return names.array;
}

char *alfred_desk_apps(void) {
    @autoreleasepool {
        NSFileManager *files = [NSFileManager defaultManager];
        NSMutableArray *found = [NSMutableArray array];
        NSArray<NSString *> *folders = @[
            @"/Applications", @"/Applications/Utilities", @"/System/Applications", @"/System/Applications/Utilities",
            [NSHomeDirectory() stringByAppendingPathComponent:@"Applications"], @"/System/Library/CoreServices/Finder.app"
        ];
        NSString *language = NSLocale.preferredLanguages.firstObject;
        language = language.length >= 2 ? [language substringToIndex:2] : @"en";
        for (NSString *folder in folders) {
            NSMutableArray<NSString *> *paths = [NSMutableArray array];
            if ([folder hasSuffix:@".app"]) {
                [paths addObject:folder];
            } else {
                for (NSString *entry in [files contentsOfDirectoryAtPath:folder error:nil]) {
                    if ([entry hasSuffix:@".app"]) [paths addObject:[folder stringByAppendingPathComponent:entry]];
                }
            }
            for (NSString *path in paths) {
                NSString *file = path.lastPathComponent.stringByDeletingPathExtension;
                NSArray<NSString *> *translated = translated_names(path);
                // Le nom montré : celui de la langue du poste, sinon celui du fichier.
                NSString *shown = file;
                NSString *resources = [path stringByAppendingPathComponent:@"Contents/Resources"];
                NSDictionary *table = [NSDictionary dictionaryWithContentsOfFile:[resources stringByAppendingPathComponent:@"InfoPlist.loctable"]];
                NSDictionary *strings = table[language];
                if ([strings isKindOfClass:[NSDictionary class]]) {
                    NSString *name = strings[@"CFBundleDisplayName"] ?: strings[@"CFBundleName"];
                    if (name.length) shown = name;
                }
                NSMutableArray<NSString *> *names = [NSMutableArray arrayWithObject:file];
                [names addObjectsFromArray:translated];
                [found addObject:@{@"id" : path, @"name" : shown, @"names" : names}];
            }
        }
        return json_of(found);
    }
}

// Nul : ouverte. Sinon, pourquoi.
char *alfred_desk_open(const char *path) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithPath:@(path)];
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        __block NSString *failure = nil;
        [[NSWorkspace sharedWorkspace] openApplicationAtURL:url
                                              configuration:[NSWorkspaceOpenConfiguration configuration]
                                          completionHandler:^(__unused NSRunningApplication *app, NSError *error) {
                                              failure = error.localizedDescription;
                                              dispatch_semaphore_signal(done);
                                          }];
        dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 10 * NSEC_PER_SEC));
        return failure ? strdup(failure.UTF8String) : NULL;
    }
}

// ---- Capture, batterie ----

int alfred_desk_capture_allowed(void) {
    if (CGPreflightScreenCaptureAccess()) return 1;
    return CGRequestScreenCaptureAccess() ? 1 : 0;
}

char *alfred_desk_capture_folder(void) {
    @autoreleasepool {
        id folder = CFBridgingRelease(CFPreferencesCopyAppValue(CFSTR("location"), CFSTR("com.apple.screencapture")));
        return [folder isKindOfClass:[NSString class]] ? strdup([folder UTF8String]) : NULL;
    }
}

// 0 : lu. 1 : pas de batterie.
int alfred_desk_battery(int *level, int *plugged, int *charging, int *minutes) {
    @autoreleasepool {
        id info = CFBridgingRelease(IOPSCopyPowerSourcesInfo());
        if (!info) return 1;
        NSArray *sources = CFBridgingRelease(IOPSCopyPowerSourcesList((__bridge CFTypeRef)info));
        for (id source in sources) {
            NSDictionary *one = (__bridge NSDictionary *)IOPSGetPowerSourceDescription((__bridge CFTypeRef)info, (__bridge CFTypeRef)source);
            if (![one[@kIOPSTypeKey] isEqual:@kIOPSInternalBatteryType]) continue;
            int max = [one[@kIOPSMaxCapacityKey] intValue];
            *level = max > 0 ? [one[@kIOPSCurrentCapacityKey] intValue] * 100 / max : 0;
            *plugged = [one[@kIOPSPowerSourceStateKey] isEqual:@kIOPSACPowerValue];
            *charging = [one[@kIOPSIsChargingKey] boolValue];
            NSNumber *left = one[@kIOPSTimeToEmptyKey];
            *minutes = left ? left.intValue : -1;
            return 0;
        }
        return 1;
    }
}

// ---- Agenda ----

char *alfred_desk_next_event(void) {
    @autoreleasepool {
        static EKEventStore *store;
        static dispatch_once_t once;
        dispatch_once(&once, ^{
          store = [[EKEventStore alloc] init];
        });
        EKAuthorizationStatus status = [EKEventStore authorizationStatusForEntityType:EKEntityTypeEvent];
        if (status == EKAuthorizationStatusNotDetermined) {
            // La fenêtre de macOS s'affiche ; la réponse servira à la demande suivante.
            EKEventStoreRequestAccessCompletionHandler asked = ^(__unused BOOL granted, __unused NSError *error) {
              [store reset];
            };
            if (@available(macOS 14.0, *)) {
                [store requestFullAccessToEventsWithCompletion:asked];
            } else {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
                [store requestAccessToEntityType:EKEntityTypeEvent completion:asked];
#pragma clang diagnostic pop
            }
            return json_of(@{@"access" : @"asked"});
        }
        // 3 : accès entier (« Authorized » avant macOS 14).
        if ((NSInteger)status != 3) return json_of(@{@"access" : @"denied"});
        NSDate *now = [NSDate date];
        NSPredicate *range = [store predicateForEventsWithStartDate:now endDate:[now dateByAddingTimeInterval:14 * 86400] calendars:nil];
        EKEvent *next = nil;
        for (EKEvent *event in [store eventsMatchingPredicate:range]) {
            if (event.allDay || [event.startDate compare:now] != NSOrderedDescending || event.status == EKEventStatusCanceled) continue;
            if (!next || [event.startDate compare:next.startDate] == NSOrderedAscending) next = event;
        }
        if (!next) return json_of(@{@"access" : @"granted"});
        NSMutableDictionary *found = [NSMutableDictionary dictionary];
        found[@"title"] = next.title ?: @"";
        found[@"at"] = @((long long)(next.startDate.timeIntervalSince1970 * 1000));
        if (next.location.length) found[@"location"] = next.location;
        return json_of(@{@"access" : @"granted", @"event" : found});
    }
}

void alfred_desk_chime(void) {
    @autoreleasepool {
        [[NSSound soundNamed:@"Glass"] play];
    }
}
