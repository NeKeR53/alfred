// Ouvre une adresse comme un clic de l’utilisateur (AP-166, `links.rs`).
//
// Une application installée peut déclarer les pages de son site (liens universels : Prime Video, app.primevideo.com).
// Ouverte sans rien préciser, l’adresse irait quand même au navigateur. macOS dit lui-même quelle application la prend, et
// respecte le réglage de l’utilisateur : aucune liste d’applications ici.
#import <AppKit/AppKit.h>

typedef void (*alfred_link_done)(void *context, const char *error);

static void alfred_open(NSURL *address, bool in_app, alfred_link_done done, void *context) {
    NSWorkspaceOpenConfiguration *how = [NSWorkspaceOpenConfiguration configuration];
    how.requiresUniversalLinks = in_app;
    [NSWorkspace.sharedWorkspace openURL:address
                           configuration:how
                       completionHandler:^(__unused NSRunningApplication *app, NSError *error) {
        if (!error) return done(context, NULL);
        // Aucune application ne la prend : l’application par défaut (navigateur, courrier).
        if (in_app) return dispatch_async(dispatch_get_main_queue(), ^{ alfred_open(address, false, done, context); });
        done(context, error.localizedDescription.UTF8String ?: "");
    }];
}

// `done` est appelé une fois, d’un fil quelconque.
void alfred_open_link(const char *url, alfred_link_done done, void *context) {
    NSString *text = [[NSString alloc] initWithUTF8String:url];
    dispatch_async(dispatch_get_main_queue(), ^{
        NSURL *address = text ? [NSURL URLWithString:text] : nil;
        if (address) alfred_open(address, [address.scheme hasPrefix:@"http"], done, context);
        else done(context, "");
        [text release];
    });
}
