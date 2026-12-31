//! Les listes que la relecture de design consulte : balises, librairies couvertes, gabarits, mots.

/// Balises HTML admises dans une page : sans apparence propre (DESIGN.md, règle 5).
pub(super) const ALLOWED_TAGS: [&str; 3] = ["form", "option", "optgroup"];

/// Entrées de socle-ui qu’une page importe.
pub(super) const SOCLE_ENTRIES: [&str; 3] = ["socle-ui", "socle-ui/markdown", "socle-ui/markdown-editor"];

/// Ce que devient chaque nom de l’ancienne `@alfred/ui` (DESIGN.md, section 15).
pub(super) const UI_REPLACEMENTS: [(&str, &str); 44] = [
    ("CollectionPage", "`ListPage` de `socle-ui` (`title`, `rows`, `columns` typées, `filters`, `actions`, `rowActions`, `empty`)"),
    ("DetailPanel", "`Drawer` de `socle-ui`, forme déclarative (`header`, `sections`, `isLoading`, `hasError`)"),
    ("SettingsPage", "`Page` et `PageSection` de `socle-ui`, avec des `Toggle`, `Select`, `TextInput` qui s’appliquent tout de suite"),
    ("openForm", "`useOpenForm()` de `socle-ui` (`await openForm({ title, fields, submitLabel, onSubmit })`)"),
    ("openModal", "`Modal` de `socle-ui` (`isOpen`, `onOpenChange`, `title`, `footer`)"),
    ("openSubpage", "`DetailPage` de `socle-ui` avec `back`, rendue à la place de la liste"),
    ("confirmAction", "`useConfirm()` de `socle-ui`, ou une `Action` `danger`"),
    ("ConfirmDialog", "`useConfirm()` de `socle-ui`, ou une `Action` `danger`"),
    ("Modal", "`Modal` de `socle-ui` (options différentes : lire sa spec)"),
    ("usePageState", "`usePageState` de `@alfred/sdk`"),
    ("Page", "`Page` et `PageSection` de `socle-ui` (tableau de bord), ou `DetailPage` (un élément ouvert)"),
    ("Section", "`PageSection` de `socle-ui`"),
    ("Stack", "`Stack` de `@alfred/kit`"),
    ("Row", "`Row` de `@alfred/kit`"),
    ("Text", "`Text` de `@alfred/kit`"),
    ("Heading", "le `title` d’une `PageSection`"),
    ("Surface", "une `PageSection` de `socle-ui`"),
    ("Grid", "`PageGrid` de `socle-ui` (blocs côte à côte, `columns` de 2 à 4), ou des `PageSection` empilées"),
    ("FeedbackBanner", "`Alert` de `socle-ui` (encart dans la zone), ou une notification"),
    ("DataTable", "`Table` de `socle-ui`, ou `ListPage` pour une collection"),
    ("DataGrid", "`Table` de `socle-ui` (`density=\"compact\"`, `groupBy`)"),
    ("ListItem", "`List` de `socle-ui` (`items`)"),
    ("KeyValueList", "`Drawer` déclaratif (`fields`), ou `PropertyRow`"),
    ("Spinner", "`ProgressBar` sans `value`, ou l’état `loading` du gabarit"),
    ("LoadingSkeleton", "`Skeleton`, ou l’état `loading` du gabarit"),
    ("Pagination", "`pagination` de `ListPage`"),
    ("TextInput", "`TextInput` de `socle-ui`"),
    ("SelectControl", "`Select` de `socle-ui`"),
    ("CheckboxControl", "`Checkbox` de `socle-ui`"),
    ("SwitchControl", "`Toggle` de `socle-ui`"),
    ("RadioControl", "`RadioButtonGroup` de `socle-ui`"),
    ("FormField", "le `label` du champ Socle (`TextInput label=…`)"),
    ("Combobox", "`ComboBox` de `socle-ui`"),
    ("MultiSelectCombobox", "`ComboBox selectionMode=\"multiple\"` de `socle-ui`"),
    ("ChoiceGroup", "`RadioButtonGroup orientation=\"horizontal\"` dans un formulaire, `SegmentedControl` pour un mode d’affichage, des onglets fixes pour des vues"),
    ("MenuButton", "`DropdownMenu` de `socle-ui` (`trigger`, `items`)"),
    ("OverflowMenu", "une `Action` sans icône : les gabarits la rangent dans « … »"),
    ("RefreshButton", "une `Action` « Actualiser » avec l’icône `RefreshCw`"),
    ("AnchoredPanel", "`Popover` de `socle-ui`"),
    ("Markdown", "`Markdown` de `socle-ui/markdown`"),
    ("MarkdownEditor", "`MarkdownEditor` de `socle-ui/markdown-editor`"),
    ("PageToolbar", "`toolbar` et `actions` de `Page`, ou `ListPage`"),
    ("ObjectHeader", "`header` de `Drawer`, ou `DetailPage`"),
    ("copyText", "`navigator.clipboard.writeText`"),
];

/// Librairies que socle-ui couvre déjà : la page prend le composant au lieu de la déclarer.
pub(super) const COVERED_LIBRARIES: [(&str, &str); 44] = [
    ("@xterm/xterm", "`<Terminal label engine={loadTerminal} connection={…} />` (xterm.js fourni par `loadTerminal` de `@alfred/sdk`)"),
    ("xterm", "`<Terminal label engine={loadTerminal} connection={…} />`"),
    ("@xterm/addon-fit", "`<Terminal>`, qui s’ajuste seul à sa place"),
    ("ansi-to-html", "`<LogViewer label lines={…} />`, qui lit les couleurs ANSI"),
    ("ansi_up", "`<LogViewer label lines={…} />`, qui lit les couleurs ANSI"),
    ("anser", "`<LogViewer label lines={…} />`, qui lit les couleurs ANSI"),
    ("react-window", "`<LogViewer>` pour un journal, `<Table>` ou `ListPage` pour des lignes"),
    ("react-virtualized", "`<LogViewer>`, `<Table>` ou `<TreeView>`, qui tiennent de longues listes"),
    ("diff", "`<DiffView label before={…} after={…} />` (ou `patch={git.diff(…).text}`)"),
    ("diff2html", "`<DiffView label patch={…} />`"),
    ("react-diff-viewer", "`<DiffView label before={…} after={…} />`"),
    ("react-diff-viewer-continued", "`<DiffView label before={…} after={…} />`"),
    ("@codemirror/merge", "`<DiffView label before={…} after={…} />`"),
    ("@codemirror/lang-markdown", "`<MarkdownEditor label value onChange />` de `socle-ui/markdown-editor`"),
    ("@uiw/react-md-editor", "`<MarkdownEditor label value onChange />` de `socle-ui/markdown-editor`"),
    ("@uiw/react-markdown-editor", "`<MarkdownEditor label value onChange />` de `socle-ui/markdown-editor`"),
    ("@mdxeditor/editor", "`<MarkdownEditor label value onChange />` de `socle-ui/markdown-editor`"),
    ("easymde", "`<MarkdownEditor label value onChange />` de `socle-ui/markdown-editor`"),
    ("react-simplemde-editor", "`<MarkdownEditor label value onChange />` de `socle-ui/markdown-editor`"),
    ("react-markdown", "`<Markdown>{texte}</Markdown>` de `socle-ui/markdown`"),
    ("marked", "`<Markdown>{texte}</Markdown>` de `socle-ui/markdown`"),
    ("markdown-it", "`<Markdown>{texte}</Markdown>` de `socle-ui/markdown`"),
    ("pdfjs-dist", "`<DocumentViewer label data={…} loadPdf={loadPdf} />` (pdf.js fourni par `loadPdf` de `@alfred/sdk`)"),
    ("react-pdf", "`<DocumentViewer label data={…} loadPdf={loadPdf} />`"),
    ("dompurify", "`<HtmlContent label html={…} />`, qui nettoie le HTML reçu"),
    ("sanitize-html", "`<HtmlContent label html={…} />`, qui nettoie le HTML reçu"),
    ("react-arborist", "`<TreeView aria-label nodes loadChildren />`"),
    ("react-complex-tree", "`<TreeView aria-label nodes loadChildren />`"),
    ("rc-tree", "`<TreeView aria-label nodes loadChildren />`"),
    ("react-accessible-treeview", "`<TreeView aria-label nodes loadChildren />`"),
    ("@mui/x-tree-view", "`<TreeView aria-label nodes loadChildren />`"),
    ("@tanstack/react-table", "`ListPage` (colonnes typées, tri, filtres), ou `<Table>`"),
    ("@tanstack/react-virtual", "`<Table>`, `<LogViewer>` ou `<TreeView>`, qui tiennent de longues listes"),
    ("ag-grid-react", "`<Table density=\"compact\" groupBy={…} />`, ou `ListPage`"),
    ("ag-grid-community", "`<Table density=\"compact\" />`, ou `ListPage`"),
    ("react-data-grid", "`<Table density=\"compact\" />`, ou `ListPage`"),
    ("@glideapps/glide-data-grid", "`<Table density=\"compact\" />`, ou `ListPage`"),
    ("@mui/x-data-grid", "`<Table>`, ou `ListPage`"),
    ("sonner", "`useNotify()` de `socle-ui` ou `shell.notify` : Alfred affiche la notification"),
    ("react-hot-toast", "`useNotify()` de `socle-ui` ou `shell.notify`"),
    ("react-toastify", "`useNotify()` de `socle-ui` ou `shell.notify`"),
    ("react-select", "`<Select>` ou `<ComboBox>` de `socle-ui`"),
    ("react-modal", "`<Modal>` de `socle-ui`"),
    ("@tanstack/react-query", "`useAlfredState` de `@alfred/sdk` pour une donnée d’un service (état partagé), `useAsync` sinon, et les états `loading`/`error` des gabarits"),
];

/// Librairies de composants « sans style » : socle-ui les enveloppe déjà, une page ne les prend pas.
pub(super) const HEADLESS: [&str; 8] = [
    "react-aria",
    "react-aria-components",
    "@react-aria",
    "@radix-ui",
    "radix-ui",
    "@headlessui/react",
    "@ariakit/react",
    "@base-ui-components/react",
];

/// Ce que la coquille ou l’hôte du cadre posent : une page ne le rend jamais.
pub(super) const SHELL_PARTS: [(&str, &str); 5] = [
    ("AppShell", "la coquille d’Alfred : la page rend seulement son gabarit"),
    ("Sidebar", "le menu de gauche d’Alfred ; une page ajoute des entrées avec `menu.setEntries` de `@alfred/sdk`"),
    ("NotificationCenter", "la cloche d’Alfred ; une page notifie avec `useNotify()` ou `shell.notify`"),
    ("SocleProvider", "l’hôte du cadre, qui enveloppe déjà la page"),
    ("SettingsPage", "la fenêtre des Réglages d’Alfred ; une page des Réglages est une `Page` avec des `PageSection` (DESIGN.md, section 7)"),
];

/// Gabarits et blocs dont `actions` reçoit une liste d’`Action`.
pub(super) const ACTION_OWNERS: [&str; 6] = ["ListPage", "Page", "PageSection", "DetailPage", "DocumentViewer", "ActionBar"];

/// Composants Socle qui demandent un nom accessible : (composant, attribut, exemple).
pub(super) const NAMED: [(&str, &str, &str); 7] = [
    ("LogViewer", "label", "« Journal du build n° 42 »"),
    ("Terminal", "label", "« Console du conteneur web »"),
    ("DiffView", "label", "« Modifications de README.md »"),
    ("DocumentViewer", "label", "« Facture F-2026-114 »"),
    ("HtmlContent", "label", "« Message de Paul »"),
    ("MarkdownEditor", "label", "« Contenu de la note »"),
    ("TreeView", "aria-label", "« Dossiers »"),
];

/// Noms de l’icône lucide du carré vide (`Square` et ses alias) : vide sans `fill`, il se lit comme une case à
/// cocher (socle-ui D-437). `CircleStop` (alias `StopCircle`) est une icône d’arrêt admise.
pub(super) const EMPTY_SQUARES: [&str; 3] = ["Square", "SquareIcon", "LucideSquare"];

/// Mots qui disent un arrêt, cherchés en minuscules dans l’action ou le bouton qui porte l’icône : son libellé,
/// `aria-label`, `title`, son `id` et le nom de sa fonction (`onPress: arreter`, `stopRun`).
pub(super) const STOP_WORDS: [&str; 5] = ["arrêt", "arret", "stop", "interromp", "abort"];

/// Où la page est placée : ses règles en dépendent.
/// Gabarits qui montrent le cadre de dépôt de toute la page (`isDraggingFiles` ; socle-ui D-382, D-416, D-418).
pub(super) const DROP_TEMPLATES: [&str; 3] = ["ListPage", "Page", "ChatPage"];

/// Attributs où un `Button` de socle-ui est à sa place : (élément, attribut). Ailleurs, une `Action` passée au
/// gabarit (DESIGN.md, règle 2 ; spec Button, Modal, EmptyState, Drawer).
pub(super) const BUTTON_SLOTS: [(&str, &str); 4] = [("Modal", "footer"), ("Dialog", "footer"), ("EmptyState", "action"), ("Section", "footer")];

/// Ce qu’une page placée en panneau rend à sa racine.
pub(super) const PANEL_ROOTS: [&str; 2] = ["Drawer", "DetailPanel"];
