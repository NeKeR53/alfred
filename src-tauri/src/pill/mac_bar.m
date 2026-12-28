// La barre des menus du Mac et l’icône d’Alfred (AP-103), lues et réglées par AppKit.
//
// En Objective-C, comme `float_panel.m` : une exception d’AppKit s’arrête ici, sans traverser Rust. Les distances sont en
// points, depuis le coin haut gauche de l’écran principal. Tout s’appelle sur le fil principal, sauf `alfred_pointer`.
#import <AppKit/AppKit.h>
#import <dlfcn.h>
#import <libproc.h>
#import <objc/runtime.h>

typedef struct {
    /// Écran du pointeur : Alfred se montre là où l’on travaille.
    double x, y, width, height;
    /// Hauteur de la barre des menus ; 0 : cachée (app en plein écran, masquage automatique).
    double bar;
    /// Centre de l’icône d’Alfred ; négatif, loin : elle n’a pas de place dans la barre.
    double icon;
    /// Bord gauche de la place libre : l’encoche, sinon le milieu de l’écran, où finissent les menus.
    double free;
} AlfredBar;

static double alfred_top(void) {
    return NSMaxY(NSScreen.screens.firstObject.frame);
}

static bool alfred_bar_shown(NSRect screen) {
    CFArrayRef list = CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, kCGNullWindowID);
    if (!list) return true;
    bool shown = false;
    for (NSDictionary *window in (NSArray *)list) {
        if ([window[(id)kCGWindowLayer] intValue] != CGWindowLevelForKey(kCGMainMenuWindowLevelKey)) continue;
        CGRect bounds = CGRectZero;
        CGRectMakeWithDictionaryRepresentation((CFDictionaryRef)window[(id)kCGWindowBounds], &bounds);
        if (fabs(bounds.origin.x - screen.origin.x) < 2 && fabs(bounds.origin.y - (alfred_top() - NSMaxY(screen))) < 2) {
            shown = true;
            break;
        }
    }
    CFRelease(list);
    return shown;
}

/// `item` : l’icône d’Alfred (`NSStatusItem`), ou rien. Rend faux si aucun écran n’est lisible.
bool alfred_read_bar(void *item, AlfredBar *out) {
    @autoreleasepool {
        @try {
            NSPoint pointer = NSEvent.mouseLocation;
            NSScreen *target = NSScreen.mainScreen;
            for (NSScreen *screen in NSScreen.screens) {
                if (NSMouseInRect(pointer, screen.frame, NO)) target = screen;
            }
            if (!target) return false;
            NSRect frame = target.frame;
            out->x = frame.origin.x;
            out->y = alfred_top() - NSMaxY(frame);
            out->width = frame.size.width;
            out->height = frame.size.height;
            // L’encoche n’existe que depuis macOS 12.
            double notch = 0;
            NSRect right = NSZeroRect;
            if (@available(macOS 12.0, *)) {
                notch = target.safeAreaInsets.top;
                right = target.auxiliaryTopRightArea;
            }
            out->bar = alfred_bar_shown(frame) ? MAX(NSMaxY(frame) - NSMaxY(target.visibleFrame), notch) : 0;
            out->free = NSIsEmptyRect(right) ? NSMidX(frame) : NSMinX(right);
            out->icon = -1e9;
            NSWindow *window = ((NSStatusItem *)item).button.window;
            NSScreen *home = window.screen;
            if (window && home) {
                // Sur un autre écran, la barre se répète : la même distance au bord droit.
                double x = NSMidX(window.frame) - NSMaxX(home.frame) + NSMaxX(frame);
                if (x > out->free && x < NSMaxX(frame)) out->icon = x;
            }
            return true;
        } @catch (NSException *exception) {
            NSLog(@"Alfred, barre des menus : %@", exception);
            return false;
        }
    }
}

/// Pose l’image de l’icône. `tinted` : le système la teinte selon la barre ; sinon elle garde ses couleurs.
void alfred_set_icon(void *item, const void *png, size_t length, double side, bool tinted) {
    @autoreleasepool {
        @try {
            NSImage *image = [[[NSImage alloc] initWithData:[NSData dataWithBytes:png length:length]] autorelease];
            image.size = NSMakeSize(side, side);
            image.template = tinted;
            ((NSStatusItem *)item).button.image = image;
        } @catch (NSException *exception) {
            NSLog(@"Alfred, icône de la barre des menus : %@", exception);
        }
    }
}

/// La barre des menus est-elle sombre ? Elle suit le fond d’écran, pas seulement le thème.
bool alfred_bar_is_dark(void *item) {
    @autoreleasepool {
        @try {
            NSAppearance *appearance = ((NSStatusItem *)item).button.effectiveAppearance;
            NSArray *names = @[ NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSAppearanceNameVibrantLight, NSAppearanceNameVibrantDark ];
            NSString *name = [appearance bestMatchFromAppearancesWithNames:names];
            return [name isEqualToString:NSAppearanceNameDarkAqua] || [name isEqualToString:NSAppearanceNameVibrantDark];
        } @catch (NSException *exception) {
            return false;
        }
    }
}

/// Met la fenêtre à sa place, puis la montre sans prendre le clavier. `shown` faux : la cache, sans la fermer.
void alfred_place_window(void *handle, double x, double y, double width, double height, bool shown) {
    @autoreleasepool {
        @try {
            NSWindow *window = (NSWindow *)handle;
            if (!shown) {
                [window orderOut:nil];
                return;
            }
            NSRect frame = NSMakeRect(x, alfred_top() - y - height, width, height);
            if (!NSEqualRects(window.frame, frame)) [window setFrame:frame display:YES];
            if (!window.visible) [window orderFrontRegardless];
        } @catch (NSException *exception) {
            NSLog(@"Alfred, place de la pastille : %@", exception);
        }
    }
}

/// Le pointeur ; rend vrai si un bouton de la souris est tenu.
bool alfred_pointer(double *x, double *y) {
    NSPoint at = NSEvent.mouseLocation;
    *x = at.x;
    *y = CGDisplayBounds(CGMainDisplayID()).size.height - at.y;
    return NSEvent.pressedMouseButtons != 0;
}

/// Secondes depuis le dernier geste de souris ou de clavier.
double alfred_idle(void) {
    return CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateHIDSystemState, kCGAnyInputEventType);
}

/// Session verrouillée ou écran éteint : personne ne verrait ce qui s’ouvre.
bool alfred_away(void) {
    if (CGDisplayIsAsleep(CGMainDisplayID())) return true;
    CFDictionaryRef session = CGSessionCopyCurrentDictionary();
    if (!session) return false;
    CFTypeRef locked = CFDictionaryGetValue(session, CFSTR("CGSSessionScreenIsLocked"));
    bool away = locked && CFGetTypeID(locked) == CFBooleanGetTypeID() && CFBooleanGetValue(locked);
    CFRelease(session);
    return away;
}

/// « Masquer automatiquement la barre des menus », pour le bureau.
bool alfred_bar_hides_itself(void) {
    return [NSUserDefaults.standardUserDefaults boolForKey:@"_HIHideMenuBar"];
}

static NSView *alfred_web_view(NSView *view) {
    if ([view isKindOfClass:NSClassFromString(@"WKWebView")]) return view;
    for (NSView *child in view.subviews) {
        NSView *found = alfred_web_view(child);
        if (found) return found;
    }
    return nil;
}

/// Qui remet le pointeur à WebKit : le propriétaire de ses propres zones de suivi. `WKWebView` n’a pas de `mouseMoved:` à
/// elle : une zone dont elle est propriétaire ne donne rien à la page (2026-12-27).
static id alfred_mouse_owner(NSView *web) {
    IMP nothing = class_getMethodImplementation([NSResponder class], @selector(mouseMoved:));
    for (NSTrackingArea *area in web.trackingAreas) {
        id owner = area.owner;
        if (owner != web && [owner respondsToSelector:@selector(mouseMoved:)] && class_getMethodImplementation([owner class], @selector(mouseMoved:)) != nothing) return owner;
    }
    return nil;
}

/// WebKit ne suit le pointeur que dans la fenêtre qui a le clavier. La pastille ne le prend pas : cette zone lui dit
/// quand même où est la souris, et le survol d’un agent montre ce qu’il fait.
void alfred_follow_pointer(void *handle) {
    @autoreleasepool {
        @try {
            NSView *web = alfred_web_view(((NSWindow *)handle).contentView);
            if (!web) return;
            id owner = alfred_mouse_owner(web);
            if (!owner) {
                NSLog(@"Alfred : WebKit n’a plus de zone de suivi connue, la pastille n’a pas de survol.");
                return;
            }
            NSTrackingAreaOptions options = NSTrackingMouseMoved | NSTrackingMouseEnteredAndExited | NSTrackingInVisibleRect | NSTrackingActiveAlways;
            [web addTrackingArea:[[[NSTrackingArea alloc] initWithRect:NSZeroRect options:options owner:owner userInfo:nil] autorelease]];
            ((NSWindow *)handle).acceptsMouseMovedEvents = YES;
        } @catch (NSException *exception) {
            NSLog(@"Alfred, survol de la pastille : %@", exception);
        }
    }
}

/// Posé sur le panneau tant que la souris est sur ce qu’il montre.
static char alfred_hovered;
/// Posé sur la classe dont `isKeyWindow` est déjà remplacé, avec la méthode d’AppKit.
static char alfred_is_key;

static IMP alfred_real_is_key(id window) {
    for (Class kind = [window class]; kind; kind = class_getSuperclass(kind)) {
        NSValue *known = objc_getAssociatedObject(kind, &alfred_is_key);
        if (known) return (IMP)known.pointerValue;
    }
    return NULL;
}

static BOOL alfred_has_keyboard(NSWindow *window) {
    IMP real = alfred_real_is_key(window);
    return real ? ((BOOL (*)(id, SEL))real)(window, @selector(isKeyWindow)) : window.keyWindow;
}

/// Seul WebKit s’entend dire que le panneau survolé a le clavier. AppKit, tao (« la fenêtre a le focus ») et Alfred
/// reçoivent la vérité : `makeKeyAndOrderFront` donne encore le clavier, les notifications du système partent encore.
static BOOL alfred_says_key(id window, __unused SEL name) {
    if (alfred_has_keyboard(window)) return YES;
    if (!objc_getAssociatedObject(window, &alfred_hovered)) return NO;
    Dl_info caller;
    return dladdr(__builtin_return_address(0), &caller) && caller.dli_fname && strstr(caller.dli_fname, "/WebKit.framework/");
}

/// WebKit ne donne aucun survol à la page d’une fenêtre qui n’a pas le clavier : ni `:hover`, ni événement de souris. La
/// pastille ne le prend pas, et ses info-bulles ne paraissaient jamais (2026-12-27). Tant que la souris est sur ce qu’il
/// montre, son panneau répond donc à WebKit qu’il l’a, et le lui annonce. Le clavier reste à l’application en cours.
/// Le délégué de la fenêtre n’entend pas cette annonce : pour tao, elle n’a pas le focus.
void alfred_hover_panel(void *handle, bool over) {
    @autoreleasepool {
        @try {
            NSWindow *window = (NSWindow *)handle;
            if (!alfred_real_is_key(window)) {
                Class panel = [window class];
                SEL name = @selector(isKeyWindow);
                Method known = class_getInstanceMethod(panel, name);
                objc_setAssociatedObject(panel, &alfred_is_key, [NSValue valueWithPointer:(void *)method_getImplementation(known)], OBJC_ASSOCIATION_RETAIN_NONATOMIC);
                class_replaceMethod(panel, name, (IMP)alfred_says_key, method_getTypeEncoding(known));
            }
            if (over == (objc_getAssociatedObject(window, &alfred_hovered) != nil)) return;
            objc_setAssociatedObject(window, &alfred_hovered, over ? @YES : nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
            // Il l’a vraiment (la saisie) : rien ne change pour WebKit.
            if (alfred_has_keyboard(window)) return;
            id<NSWindowDelegate> delegate = window.delegate;
            window.delegate = nil;
            @try {
                NSString *said = over ? NSWindowDidBecomeKeyNotification : NSWindowDidResignKeyNotification;
                [NSNotificationCenter.defaultCenter postNotificationName:said object:window];
            } @finally {
                window.delegate = delegate;
            }
        } @catch (NSException *exception) {
            NSLog(@"Alfred, survol de la pastille : %@", exception);
        }
    }
}

/// Montre un panneau et lui donne le clavier sans activer Alfred (pastille, grande vue) : caché, il le rend à l’app en cours.
void alfred_take_keyboard(void *handle) {
    @autoreleasepool {
        @try {
            NSWindow *window = (NSWindow *)handle;
            // La marque du survol se retire le temps de prendre le clavier : AppKit part d’une fenêtre ordinaire.
            id hovered = objc_getAssociatedObject(window, &alfred_hovered);
            objc_setAssociatedObject(window, &alfred_hovered, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
            [window makeKeyAndOrderFront:nil];
            NSView *web = alfred_web_view(window.contentView);
            if (web) [window makeFirstResponder:web];
            objc_setAssociatedObject(window, &alfred_hovered, hovered, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        } @catch (NSException *exception) {
            NSLog(@"Alfred, clavier de la pastille : %@", exception);
        }
    }
}

/// Montre un panneau devant sans lui donner le clavier : la grande vue ouverte sans geste (AP-150).
void alfred_show_quietly(void *handle) {
    @autoreleasepool {
        @try {
            [(NSWindow *)handle orderFrontRegardless];
        } @catch (NSException *exception) {
            NSLog(@"Alfred, grande vue : %@", exception);
        }
    }
}

/// Rend le clavier : la pastille reste, l’app en cours le reprend.
void alfred_release_keyboard(void *handle) {
    @autoreleasepool {
        @try {
            NSWindow *window = (NSWindow *)handle;
            if (!alfred_has_keyboard(window)) return;
            // AppKit n’a pas d’appel pour « ne plus être la fenêtre active » : la retirer puis la remettre le fait.
            [window orderOut:nil];
            [window orderFrontRegardless];
        } @catch (NSException *exception) {
            NSLog(@"Alfred, clavier de la pastille : %@", exception);
        }
    }
}

/// « Réduire la transparence », dans les réglages d’accessibilité.
bool alfred_reduces_transparency(void) {
    @autoreleasepool {
        return NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceTransparency;
    }
}

/// Le fond de la grande vue : un voile, et le flou de ce qui est derrière. `NSVisualEffectView` n’a qu’un flou, trop fort :
/// ce réglage du système, celui des terminaux, en donne la force. Il n’est pas documenté : absent, le voile reste seul.
/// Un voile invisible laisse aussi passer les clics.
void alfred_veil(void *handle, int blur, double alpha, double white) {
    typedef int (*Connection)(void);
    typedef int (*Blur)(int, int, int);
    static Connection connection;
    static Blur setBlur;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        connection = (Connection)dlsym(RTLD_DEFAULT, "CGSMainConnectionID");
        setBlur = (Blur)dlsym(RTLD_DEFAULT, "CGSSetWindowBackgroundBlurRadius");
    });
    @autoreleasepool {
        @try {
            NSWindow *window = (NSWindow *)handle;
            window.backgroundColor = [NSColor colorWithSRGBRed:white green:white blue:white alpha:alpha];
            if (connection && setBlur) setBlur(connection(), (int)window.windowNumber, blur);
        } @catch (NSException *exception) {
            NSLog(@"Alfred, fond de la grande vue : %@", exception);
        }
    }
}

/// Le nom du processus qui envoie l’événement Apple en cours (Dock, centre de notifications, `open`…) ; vide : inconnu.
void alfred_event_sender(char *name, size_t size) {
    name[0] = 0;
    @autoreleasepool {
        @try {
            NSAppleEventDescriptor *event = NSAppleEventManager.sharedAppleEventManager.currentAppleEvent;
            pid_t pid = [event attributeDescriptorForKeyword:keySenderPIDAttr].int32Value;
            if (pid > 0) proc_name(pid, name, (uint32_t)size);
        } @catch (NSException *exception) {
            NSLog(@"Alfred, expéditeur : %@", exception);
        }
    }
}

/// La dernière application devant qui n’est pas Alfred, en mémoire seulement.
static pid_t alfred_front;

static void alfred_note_front(NSRunningApplication *app) {
    if (app && app.processIdentifier != getpid()) alfred_front = app.processIdentifier;
}

void alfred_watch_front(void) {
    NSNotificationCenter *center = NSWorkspace.sharedWorkspace.notificationCenter;
    [center addObserverForName:NSWorkspaceDidActivateApplicationNotification object:nil queue:nil usingBlock:^(NSNotification *note) {
        alfred_note_front(note.userInfo[NSWorkspaceApplicationKey]);
    }];
    alfred_note_front(NSWorkspace.sharedWorkspace.frontmostApplication);
}

/// Rend le devant à l’application d’avant : le système a activé Alfred pour une notification.
void alfred_give_front_back(void) {
    @autoreleasepool {
        @try {
            NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:alfred_front];
            if (!app) return;
            // Depuis macOS 14, l’activation se cède avant de se demander.
            if (@available(macOS 14.0, *)) [NSApp yieldActivationToApplication:app];
            [app activateWithOptions:0];
        } @catch (NSException *exception) {
            NSLog(@"Alfred, application d’avant : %@", exception);
        }
    }
}
