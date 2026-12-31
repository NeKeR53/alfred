//! Le client tel qu’il est écrit et tel qu’une requête s’en sert : formes du fichier, mise au propre, compte résolu.

use super::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AuthKind {
    #[default]
    None,
    Bearer,
    ApiKey,
    Basic,
    Oauth2,
    ClientCredentials,
    /// Connexion par identifiant et mot de passe qui rend un jeton (Portainer, OpenBao userpass) : Alfred fait la
    /// requête de connexion, garde le jeton au trousseau et le pose sur chaque requête (voir `sessions`).
    Session,
    /// Toute l’adresse du compte est secrète (agenda publié dont l’adresse porte un jeton) : elle vit au trousseau.
    SecretUrl,
}

impl AuthKind {
    /// Type d’entrée du coffre que cette authentification attend.
    pub fn vault_kind(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Bearer | Self::ApiKey | Self::SecretUrl => Some(vault::KIND_TOKEN),
            Self::Basic | Self::Session => Some(vault::KIND_BASIC),
            Self::Oauth2 => Some(vault::KIND_OAUTH2),
            Self::ClientCredentials => Some(vault::KIND_CLIENT_CREDENTIALS),
        }
    }

    /// Jeton obtenu par Alfred auprès d’un serveur de jetons, donc renouvelable sans l’utilisateur.
    pub fn uses_token_endpoint(self) -> bool {
        matches!(self, Self::Oauth2 | Self::ClientCredentials)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Auth {
    #[serde(rename = "type")]
    pub kind: AuthKind,
    /// Identifiant de l’entrée du coffre ; jamais la valeur.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
    /// `apiKey` : en-tête qui porte la clé…
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    /// … précédée de ce préfixe (« Token  », par exemple)…
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// … ou paramètre d’URL qui la porte.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query_param: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_url: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
    /// `session` : requête de connexion qui rend le jeton.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login: Option<SessionLogin>,
    /// `session` : où poser le jeton obtenu ; à défaut, `Authorization: Bearer <jeton>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apply: Option<SessionApply>,
}

/// Requête de connexion d’une méthode `session`. Dans `path` et dans les textes de `body`, `{username}`,
/// `{password}` et les paramètres du compte (`{realm}`…) sont remplacés au moment de la connexion, jamais ailleurs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionLogin {
    /// `POST` par défaut.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub method: String,
    /// Chemin sous l’adresse du compte (`/api/auth`, `/v1/auth/userpass/login/{username}`).
    pub path: String,
    /// Corps envoyé en JSON (ou en formulaire avec `form`), modèle des champs à remplir.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<Value>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub form: bool,
    /// Où lire le jeton : chemin pointé dans la réponse JSON (`jwt`, `auth.client_token`), ou `header:<nom>`.
    pub token: String,
    /// Chemin pointé de la durée de vie du jeton, en secondes (`auth.lease_duration`) ; 0 ou absent : sans échéance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_in: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionApply {
    pub header: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
}

/// Paramètre non secret d’un compte, déclaré par sa méthode (royaume Keycloak, montage OpenBao, endpoint
/// Portainer) : saisi avec le compte, gardé dans son fichier, lu par les fonctions par `client(id).params()`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ParamDef {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub example: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub help: String,
    /// Valeur proposée quand l’utilisateur ne saisit rien.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
}

/// Réponses scellées : les champs déclarés d’une réponse dont le chemin correspond ne parviennent à la fonction que
/// sous forme de références (voir `secret_refs`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SealedRule {
    /// Chemin sous l’adresse du compte : `*` vaut un segment, `**` la suite du chemin, `{param}` un paramètre du
    /// compte (ou un segment quelconque s’il n’en a pas).
    pub path: String,
    /// Méthodes HTTP concernées ; toutes à défaut.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub methods: Vec<String>,
    /// Champs scellés, en chemins pointés avec `*` (`data.data.*`) ; sans champ, toute la réponse.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
}

/// Ce qu’Alfred utilise pour une requête : une instance d’un client, son adresse et son authentification résolues.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Client {
    pub id: String,
    /// Instance du client ; `default` pour un client à une seule instance.
    #[serde(skip)]
    pub instance: String,
    pub label: String,
    pub base_url: String,
    pub auth: Auth,
    /// En-têtes fixes ajoutés à chaque requête (`Accept`…). Jamais d’authentification : elle vient du coffre.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// Chemin lu par le bouton Tester, celui du client (voir `ClientDef::test_path`).
    #[serde(skip)]
    pub test_path: Option<String>,
    /// Le certificat du serveur est accepté sans vérification (option avancée du compte).
    #[serde(skip)]
    pub insecure_tls: bool,
    /// Paramètres non secrets du compte (`realm`, `mount`…), déjà complétés de leurs valeurs par défaut.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
    /// Réponses scellées du service (voir `SealedRule`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sealed: Vec<SealedRule>,
    /// Paramètres obligatoires que le compte n’a pas encore (leurs noms) : le compte reste invalide.
    #[serde(skip)]
    pub missing_params: Vec<String>,
    /// Hôtes vers lesquels une redirection est suivie (voir `ClientDef::redirect_hosts`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub redirect_hosts: Vec<String>,
    /// Schémas d’un compte d’outil (voir `ClientDef::schemes`).
    #[serde(skip)]
    pub schemes: Vec<String>,
}

/// Instance d’un client écrit sous sa forme simple (une adresse, une authentification), et méthode qu’elle utilise.
pub const DEFAULT_INSTANCE: &str = "default";

/// Façon de s’authentifier auprès du service, déclarée dans le client ; chaque instance en choisit une. Dans une
/// adresse d’autorisation ou de jetons, `{url}` devient l’adresse de l’instance.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AuthMethod {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(flatten)]
    pub auth: Auth,
    /// Aide du parcours de configuration, propre à cette méthode : une consigne de trois lignes au plus (où créer le
    /// jeton, quels droits lui donner). Jamais lue pour une requête.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub help: String,
    /// Page du service où l’utilisateur crée son jeton ou sa clé : le parcours l’ouvre par « Créer mon jeton ».
    /// `{url}` y devient l’adresse du compte. À ne pas confondre avec `tokenUrl`, le serveur de jetons d’OAuth.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_page: Option<String>,
    /// Adresse d’exemple, montrée dans le champ de l’adresse du compte (`https://acme.atlassian.net`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url_example: Option<String>,
    /// OAuth 2 : identifiant public de l’application que le module a déclarée chez le service. Avec lui, le
    /// parcours propose « Se connecter avec… » sans rien faire saisir : la connexion se fait par PKCE.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    /// Paramètres non secrets que l’utilisateur saisit avec le compte (`{ "id": "realm", "label": "Royaume" }`).
    /// `{realm}` se remplace ensuite dans `authorizationUrl`, `tokenUrl`, la connexion `session`, les règles
    /// `sealed` et le chemin d’une requête.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<ParamDef>,
}

/// Compte ou installation du service : son adresse, la méthode choisie et l’entrée du coffre qui la sert. Seul
/// l’utilisateur, dans les Réglages, en crée ou en modifie une.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Instance {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Adresse de base de l’instance ; à défaut, celle du client.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub method: String,
    /// Identifiant de l’entrée du coffre ; jamais la valeur.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
    /// Options avancées du compte, pour une subtilité que le module ne peut pas prévoir : en-têtes ajoutés à ceux
    /// du client (et prioritaires sur eux)…
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// … et certificat du serveur accepté sans vérification (serveur interne à certificat auto-signé).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub insecure_tls: bool,
    /// Valeurs des paramètres déclarés par la méthode (`realm` → `equipe`). Jamais de secret : elles sont versionnées.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
}

/// Fichier `clients/<id>.json`, sous l’une de ses deux formes : un client à une seule instance (`baseUrl`, `auth`
/// avec son entrée du coffre), ou un client à plusieurs instances (`methods`, `instances`). En mémoire, il est
/// toujours déplié : `auth` est vide, `methods` et `instances` portent tout.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClientDef {
    pub id: String,
    pub label: String,
    /// Adresse par défaut des instances qui n’en ont pas.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub base_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth: Option<Auth>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub methods: Vec<AuthMethod>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub instances: Vec<Instance>,
    /// Chemin lu par le bouton Tester (`/me`, `/labels`…), pour chaque instance ; sans lui, la racine de l’adresse.
    /// Beaucoup d’API n’ont rien à la racine : un chemin qui demande l’authentification vérifie aussi le secret.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub test_path: Option<String>,
    /// Réponses scellées : chemins dont certains champs (valeurs d’un coffre, jetons émis) ne parviennent aux
    /// fonctions que sous forme de références.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sealed: Vec<SealedRule>,
    /// Hôtes vers lesquels Alfred suit une redirection du service (`media.exemple.com`, `*.cdn.exemple.com` pour
    /// tous ses sous-domaines), en HTTPS, pour une lecture (`GET`, `HEAD`). La requête suivante part nue : ni
    /// l’authentification, ni les en-têtes du client ou de la fonction. Sans eux, seule une redirection vers la même
    /// origine est suivie.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub redirect_hosts: Vec<String>,
    /// Service qui ne parle pas HTTP, joint par un outil en ligne de commande du module (broker MQTT) : schémas
    /// permis pour l’adresse de ses comptes (`["mqtt", "mqtts", "ws", "wss"]`). Alfred garde leurs identifiants au
    /// coffre, ne fait jamais de requête web vers eux, et les teste lui-même (voir `tool_accounts`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub schemes: Vec<String>,
}

pub(super) fn clean(value: &mut Option<String>) {
    *value = value.take().map(|text| text.trim().to_string()).filter(|text| !text.is_empty());
}

impl Auth {
    /// Retire les espaces et les champs sans objet pour le type d’authentification : le fichier reste lisible et
    /// ne garde pas, par exemple, l’en-tête d’une ancienne clé d’API.
    pub(super) fn normalize(&mut self) {
        for value in [
            &mut self.secret,
            &mut self.header,
            &mut self.query_param,
            &mut self.authorization_url,
            &mut self.token_url,
        ] {
            clean(value);
        }
        // Le préfixe garde ses espaces : « Token  » en a besoin.
        self.prefix = self.prefix.take().filter(|prefix| !prefix.is_empty());
        self.scopes = std::mem::take(&mut self.scopes)
            .into_iter()
            .map(|scope| scope.trim().to_string())
            .filter(|scope| !scope.is_empty())
            .collect();
        if self.kind != AuthKind::ApiKey {
            (self.header, self.prefix, self.query_param) = (None, None, None);
        }
        if self.kind != AuthKind::Oauth2 {
            self.authorization_url = None;
        }
        if !self.kind.uses_token_endpoint() {
            self.token_url = None;
            self.scopes.clear();
        }
        if self.kind == AuthKind::None {
            self.secret = None;
        }
        if self.kind == AuthKind::Session {
            crate::accounts::sessions::normalize(self);
        } else {
            (self.login, self.apply) = (None, None);
        }
    }

    /// `{url}` remplacé par l’adresse de l’instance dans les adresses d’autorisation et de jetons.
    pub(super) fn for_instance(&self, root: &str, params: &BTreeMap<String, String>) -> Auth {
        let mut auth = self.clone();
        for value in [&mut auth.authorization_url, &mut auth.token_url].into_iter().flatten() {
            *value = fill_params(&value.replace("{url}", root), params);
        }
        auth
    }
}

/// Remplace `{param}` par la valeur du paramètre du compte, encodée comme un segment de chemin : une valeur ne peut
/// ni ajouter de segment ni sortir de l’adresse. Un nom inconnu reste tel quel.
pub fn fill_params(text: &str, params: &BTreeMap<String, String>) -> String {
    let mut text = text.to_string();
    for (name, value) in params {
        let pattern = format!("{{{name}}}");
        if text.contains(&pattern) {
            let encoded: String = url::form_urlencoded::byte_serialize(value.as_bytes()).collect();
            text = text.replace(&pattern, &encoded.replace('+', "%20"));
        }
    }
    text
}

impl Client {
    pub fn base(&self) -> AppResult<Url> {
        account_url(&self.base_url, crate::kernel::i18n::fr("L’adresse de base du client"), &self.schemes)
    }

    /// Compte d’un service joint par un outil (adresse `mqtt://`…) : jamais de requête web vers lui.
    pub fn is_tool_account(&self) -> bool {
        !self.schemes.is_empty()
    }

    /// Clé de la validation de l’utilisateur : une par instance. Celle d’un client à une seule instance est son
    /// identifiant, comme avant que les instances existent.
    pub(super) fn trust_key(&self) -> String {
        trust_key(&self.id, &self.instance)
    }
}

pub(super) fn trust_key(client: &str, instance: &str) -> String {
    if instance.is_empty() || instance == DEFAULT_INSTANCE {
        client.to_string()
    } else {
        format!("{client}#{instance}")
    }
}

impl Instance {
    pub(super) fn normalize(&mut self) {
        self.label = self.label.trim().to_string();
        self.id = self.id.trim().to_string();
        if self.id.is_empty() && !self.label.is_empty() {
            self.id = slug(&self.label);
        }
        self.method = self.method.trim().to_string();
        clean(&mut self.url);
        clean(&mut self.secret);
        clean_headers(&mut self.headers);
        self.params = std::mem::take(&mut self.params)
            .into_iter()
            .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
            .filter(|(name, value)| !name.is_empty() && !value.is_empty())
            .collect();
    }

    /// Nom affiché : l’instance d’un client à une seule instance n’en a pas toujours.
    pub fn display_label(&self) -> &str {
        if self.label.is_empty() {
            "Principale"
        } else {
            &self.label
        }
    }
}

impl ClientDef {
    /// Déplie la forme simple : son authentification devient la méthode `default`, son adresse et son entrée du
    /// coffre l’instance `default`.
    pub(super) fn expand(&mut self) {
        if self.methods.is_empty() {
            let mut auth = self.auth.take().unwrap_or_default();
            let secret = auth.secret.take();
            self.methods.push(AuthMethod { id: DEFAULT_INSTANCE.to_string(), auth, ..Default::default() });
            if self.instances.is_empty() && !self.base_url.trim().is_empty() {
                self.instances.push(Instance {
                    id: DEFAULT_INSTANCE.to_string(),
                    method: DEFAULT_INSTANCE.to_string(),
                    secret,
                    ..Instance::default()
                });
            }
        }
        self.auth = None;
    }

    /// Fichier écrit sous la forme simple, avec son instance : vrai quand c’est cette forme qui a été reçue.
    pub(super) fn carries_instance(&self) -> bool {
        self.methods.is_empty()
    }

    /// Un client que la forme simple suffit à écrire : il garde le fichier qu’il avait avant les instances.
    pub fn is_simple(&self) -> bool {
        let [method] = self.methods.as_slice() else { return false };
        let [instance] = self.instances.as_slice() else { return false };
        method.id == DEFAULT_INSTANCE
            && method.label.is_empty()
            && instance.id == DEFAULT_INSTANCE
            && instance.method == DEFAULT_INSTANCE
            && instance.label.is_empty()
            && instance.url.is_none()
            && instance.headers.is_empty()
            && !instance.insecure_tls
            && instance.params.is_empty()
            && method.params.is_empty()
            && !self.base_url.is_empty()
    }

    /// Contenu écrit sur le disque : la forme simple quand elle suffit.
    pub(super) fn to_file(&self) -> ClientDef {
        let mut file = self.clone();
        if self.is_simple() {
            let mut auth = file.methods.remove(0).auth;
            auth.secret = file.instances.remove(0).secret;
            file.auth = Some(auth);
        }
        file
    }

    pub(super) fn normalize(&mut self) {
        self.expand();
        self.label = self.label.trim().to_string();
        self.id = self.id.trim().to_string();
        if self.id.is_empty() && !self.label.is_empty() {
            self.id = slug(&self.label);
        }
        self.base_url = self.base_url.trim().to_string();
        clean(&mut self.test_path);
        clean_headers(&mut self.headers);
        let mut hosts: Vec<String> = Vec::new();
        for host in self.redirect_hosts.drain(..) {
            let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
            if !host.is_empty() && !hosts.contains(&host) {
                hosts.push(host);
            }
        }
        self.redirect_hosts = hosts;
        let mut schemes: Vec<String> = Vec::new();
        for scheme in self.schemes.drain(..) {
            let scheme = scheme.trim().trim_end_matches("://").to_ascii_lowercase();
            if !scheme.is_empty() && !schemes.contains(&scheme) {
                schemes.push(scheme);
            }
        }
        self.schemes = schemes;
        for method in &mut self.methods {
            method.id = method.id.trim().to_string();
            if method.id.is_empty() && !method.label.is_empty() {
                method.id = slug(&method.label);
            }
            method.label = method.label.trim().to_string();
            method.help = method.help.trim().to_string();
            clean(&mut method.token_page);
            clean(&mut method.url_example);
            clean(&mut method.client_id);
            if method.auth.kind != AuthKind::Oauth2 {
                method.client_id = None;
            }
            for param in &mut method.params {
                param.id = param.id.trim().to_string();
                param.label = param.label.trim().to_string();
                param.help = param.help.trim().to_string();
                clean(&mut param.example);
                clean(&mut param.default);
            }
            method.auth.normalize();
            // Le secret appartient à l’instance, jamais à la méthode.
            method.auth.secret = None;
        }
        for instance in &mut self.instances {
            instance.normalize();
        }
        for rule in &mut self.sealed {
            rule.path = rule.path.trim().to_string();
            rule.methods = rule.methods.iter().map(|method| method.trim().to_ascii_uppercase()).filter(|m| !m.is_empty()).collect();
            rule.fields = rule.fields.iter().map(|field| field.trim().to_string()).filter(|f| !f.is_empty()).collect();
        }
    }

    pub fn method(&self, id: &str) -> Option<&AuthMethod> {
        self.methods.iter().find(|method| method.id == id)
    }

    pub(super) fn find_instance(&self, id: &str) -> Option<&Instance> {
        self.instances.iter().find(|instance| instance.id == id)
    }

    /// L’instance demandée, ou la première (celle par défaut) quand la demande n’en nomme pas.
    pub fn instance(&self, wanted: Option<&str>) -> AppResult<&Instance> {
        match wanted.map(str::trim).filter(|wanted| !wanted.is_empty()) {
            Some(id) => self.find_instance(id).ok_or_else(|| {
                let known: Vec<&str> = self.instances.iter().map(|instance| instance.id.as_str()).collect();
                AppError::new(format!(
                    "Le client « {} » n’a pas d’instance « {id} ». Instances : {}.",
                    self.label,
                    if known.is_empty() { "aucune".to_string() } else { known.join(", ") }
                ))
            }),
            None => self.instances.first().ok_or_else(|| {
                AppError::new(format!(
                    "Le service « {} » n’a aucun compte : en ajouter un dans Réglages › Comptes.",
                    self.label
                ))
            }),
        }
    }

    /// Requête vers une instance : son adresse, la méthode qu’elle a choisie et son entrée du coffre.
    pub fn resolve_instance(&self, instance: &Instance) -> AppResult<Client> {
        let method = self.method(&instance.method).ok_or_else(|| {
            AppError::new(format!(
                "L’instance « {} » du client « {} » utilise la méthode « {} », qui n’existe plus : en choisir une autre dans Réglages › Comptes.",
                instance.display_label(),
                self.label,
                instance.method
            ))
        })?;
        let base_url = instance.url.clone().unwrap_or_else(|| self.base_url.clone());
        // Paramètres de la méthode : la valeur du compte, sinon celle par défaut ; ceux qui manquent rendent le
        // compte invalide (`Client::validate`), ceux que la méthode ne déclare pas sont ignorés.
        let mut params = BTreeMap::new();
        let mut missing_params = Vec::new();
        for param in &method.params {
            match instance.params.get(&param.id).or(param.default.as_ref()).filter(|value| !value.is_empty()) {
                Some(value) => {
                    params.insert(param.id.clone(), value.clone());
                }
                None if !param.optional => {
                    missing_params.push(if param.label.is_empty() { param.id.clone() } else { param.label.clone() })
                }
                None => {}
            }
        }
        let mut auth = method.auth.for_instance(base_url.trim_end_matches('/'), &params);
        auth.secret = instance.secret.clone().filter(|_| auth.kind != AuthKind::None);
        let label = if self.instances.len() > 1 {
            format!("{} — {}", self.label, instance.display_label())
        } else {
            self.label.clone()
        };
        Ok(Client {
            id: self.id.clone(),
            instance: instance.id.clone(),
            label,
            base_url,
            auth,
            headers: {
                let mut headers = self.headers.clone();
                // Un en-tête du compte remplace celui du client, quelle que soit sa casse.
                for (name, value) in &instance.headers {
                    headers.retain(|known, _| !known.eq_ignore_ascii_case(name));
                    headers.insert(name.clone(), value.clone());
                }
                headers
            },
            test_path: self.test_path.clone(),
            insecure_tls: instance.insecure_tls,
            params,
            missing_params,
            sealed: self.sealed.clone(),
            redirect_hosts: self.redirect_hosts.clone(),
            schemes: self.schemes.clone(),
        })
    }

    pub fn effective(&self, wanted: Option<&str>) -> AppResult<Client> {
        self.resolve_instance(self.instance(wanted)?)
    }
}
