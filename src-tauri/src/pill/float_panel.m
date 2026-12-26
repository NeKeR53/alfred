// Réglage d’un panneau flottant de la pastille, avec son filet.
//
// En Objective-C et pas en Rust : en release (`panic = "abort"`), Rust s’arrête dès qu’une exception traverse une de ses
// fonctions, même sous `objc2::exception::catch`. Ici, seules des fonctions d’AppKit séparent l’exception de `@catch`.
#import <AppKit/AppKit.h>

enum { AlfredFloatDone = 0, AlfredFloatOrdinary = 1, AlfredFloatException = 2 };

/// AppKit ne dit au système « un clic n’active pas l’app » que pour un panneau né non activant. Posé après coup, le style
/// change sans que le système le sache : fermer une carte activait Alfred, et macOS partait vers l’espace de sa grande
/// fenêtre (2026-12-26). Cet appel n’est pas documenté : absent, le panneau reste comme avant.
static void alfred_never_activates(NSWindow *window) {
    SEL say = NSSelectorFromString(@"_setPreventsActivation:");
    if (![window respondsToSelector:say]) {
        NSLog(@"Alfred : un clic sur la pastille peut activer l’app, _setPreventsActivation: manque.");
        return;
    }
    ((void (*)(id, SEL, BOOL))[window methodForSelector:say])(window, say, YES);
}

/// `panel` : la fenêtre doit être un panneau, réglé pour se voir par-dessus une app en plein écran. `level` :
/// `NSIntegerMin` pour garder le sien. `behavior` calcule le comportement d’espace (côté Rust, sans appel AppKit).
/// Une exception écrit son nom et sa raison dans `reason`.
int alfred_float_panel(void *handle, bool panel, NSInteger level, NSUInteger (*behavior)(NSUInteger), char *reason, size_t size) {
    @autoreleasepool {
        @try {
            NSWindow *window = (NSWindow *)handle;
            int done = AlfredFloatDone;
            if (panel && [window isKindOfClass:[NSPanel class]]) {
                window.styleMask |= NSWindowStyleMaskNonactivatingPanel;
                alfred_never_activates(window);
                // Un panneau se cache d’office quand son app perd la main : la pastille reste.
                window.hidesOnDeactivate = NO;
                // Alfred masqué (⌘H), la pastille et la grande vue se montrent encore, sans le démasquer (AP-149).
                window.canHide = NO;
                window.collectionBehavior = behavior(window.collectionBehavior);
            } else if (panel) {
                done = AlfredFloatOrdinary;
            }
            if (level != NSIntegerMin) {
                window.level = level;
            }
            // La page anime la pastille. L’animation d’AppKit, elle, garde un fil à chaque ouverture, sans fin ; à 64,
            // la file du système est pleine et Alfred attend.
            window.animationBehavior = NSWindowAnimationBehaviorNone;
            return done;
        } @catch (NSException *exception) {
            NSString *text = [NSString stringWithFormat:@"%@ : %@", exception.name, exception.reason];
            strlcpy(reason, text.UTF8String ?: "", size);
            return AlfredFloatException;
        }
    }
}
