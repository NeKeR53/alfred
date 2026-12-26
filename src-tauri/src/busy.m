// Alfred reste éveillé pendant qu’il travaille (AP-148, `busy.rs`).
//
// Fenêtre cachée ou écran éteint, WebKit met le processus d’une page en priorité de fond : sur un Mac chargé, une attente
// de 5 s d’un script y durait 57 s. Tant qu’un appel JavaScript attend une réponse, WebKit le garde au premier plan :
// c’est la seule voie publique, mesurée. Le processus principal, lui, prend une activité `NSProcessInfo` contre App Nap,
// qui n’empêche jamais le Mac de dormir. Tout s’appelle sur le fil principal.
#import <Foundation/Foundation.h>
#import <WebKit/WebKit.h>

static id<NSObject> alfred_activity = nil;

void alfred_busy_process(bool busy) {
    if (busy && !alfred_activity) {
        alfred_activity = [[NSProcessInfo.processInfo beginActivityWithOptions:NSActivityUserInitiatedAllowingIdleSystemSleep
                                                                        reason:@"Alfred travaille"] retain];
    } else if (!busy && alfred_activity) {
        [NSProcessInfo.processInfo endActivity:alfred_activity];
        [alfred_activity release];
        alfred_activity = nil;
    }
}

// Dans un monde JavaScript à part : la page ne voit ni ne touche la promesse. La redemander quand elle est tenue ne fait
// rien ; après un rechargement de la page, elle la reprend. Le monde est gardé : libéré puis redemandé, son nom en donne
// un autre, où la promesse n’existe pas, et le relâchement ne relâchait rien.
void alfred_busy_webview(void *view, bool busy) {
    WKWebView *web = (WKWebView *)view;
    static WKContentWorld *world = nil;
    if (!world) world = [[WKContentWorld worldWithName:@"alfred-busy"] retain];
    if (busy) {
        [web callAsyncJavaScript:@"if (!window.alfredBusy) await new Promise((done) => { window.alfredBusy = done; });"
                       arguments:nil
                         inFrame:nil
                  inContentWorld:world
               completionHandler:nil];
    } else {
        [web evaluateJavaScript:@"window.alfredBusy?.(); window.alfredBusy = undefined;"
                        inFrame:nil
                 inContentWorld:world
              completionHandler:nil];
    }
}
