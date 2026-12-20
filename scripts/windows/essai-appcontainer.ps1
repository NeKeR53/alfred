<#
.SYNOPSIS
  Essai autonome du bac à sable Windows des agents d'Alfred (AppContainer), sans droits d'administrateur.

.DESCRIPTION
  À lancer sur le poste à vérifier (poste d'entreprise : AppLocker, WDAC, EDR), depuis un PowerShell ordinaire, jamais
  « en tant qu'administrateur » :

      powershell -NoProfile -ExecutionPolicy Bypass -File .\essai-appcontainer.ps1

  Le script :
    1. crée un profil AppContainer de test (sous votre profil, sans élévation) ;
    2. crée trois dossiers de test dans votre dossier personnel : accordé en lecture-écriture, accordé en lecture
       seule, refusé (placé dans le dossier accordé, comme un skill refusé dans l'espace) ;
    3. pose les autorisations (ACE) du conteneur avec icacls ;
    4. lance des processus dans le conteneur : cmd, un shell enfant, curl, et OpenCode s'il est installé ;
    5. affiche un tableau OK / ÉCHEC, l'écrit dans un fichier texte, puis nettoie tout (ACE, dossiers, profil).

  Rien n'est envoyé ailleurs. Renvoyez le tableau (ou le fichier dont le chemin s'affiche à la fin).

.PARAMETER CI
  Pour la CI (runner administrateur) : la ligne « sans droits d'administrateur » ne compte pas, et le script sort en
  erreur au premier ÉCHEC des autres lignes.
#>
param([switch] $CI)

# Les erreurs des programmes (icacls) sont lues dans leur sortie ; celles de .NET passent par try/catch.
$ErrorActionPreference = 'Continue'

$source = @"
using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using Microsoft.Win32.SafeHandles;

public static class AlfredConteneur
{
    [DllImport("userenv.dll", CharSet = CharSet.Unicode)]
    static extern int CreateAppContainerProfile(string name, string display, string description, IntPtr capabilities, int count, out IntPtr sid);
    [DllImport("userenv.dll", CharSet = CharSet.Unicode)]
    static extern int DeriveAppContainerSidFromAppContainerName(string name, out IntPtr sid);
    [DllImport("userenv.dll", CharSet = CharSet.Unicode)]
    public static extern int DeleteAppContainerProfile(string name);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool ConvertSidToStringSidW(IntPtr sid, out IntPtr text);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool ConvertStringSidToSidW(string text, out IntPtr sid);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern IntPtr LocalFree(IntPtr memory);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool InitializeProcThreadAttributeList(IntPtr list, int count, int flags, ref IntPtr size);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool UpdateProcThreadAttribute(IntPtr list, uint flags, IntPtr attribute, IntPtr value, IntPtr size, IntPtr previous, IntPtr returned);
    [DllImport("kernel32.dll")]
    static extern void DeleteProcThreadAttributeList(IntPtr list);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool CreatePipe(out IntPtr read, out IntPtr write, ref SECURITY_ATTRIBUTES attributes, int size);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool SetHandleInformation(IntPtr handle, int mask, int flags);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern uint WaitForSingleObject(IntPtr handle, uint milliseconds);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool GetExitCodeProcess(IntPtr process, out uint code);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool TerminateProcess(IntPtr process, uint code);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateProcessW(string application, StringBuilder commandLine, IntPtr processAttributes, IntPtr threadAttributes,
        bool inheritHandles, uint flags, IntPtr environment, string cwd, ref STARTUPINFOEX startup, out PROCESS_INFORMATION information);

    [StructLayout(LayoutKind.Sequential)]
    struct SECURITY_ATTRIBUTES { public int nLength; public IntPtr lpSecurityDescriptor; public int bInheritHandle; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct STARTUPINFO
    {
        public int cb; public string lpReserved; public string lpDesktop; public string lpTitle;
        public int dwX; public int dwY; public int dwXSize; public int dwYSize; public int dwXCountChars; public int dwYCountChars;
        public int dwFillAttribute; public int dwFlags; public short wShowWindow; public short cbReserved2;
        public IntPtr lpReserved2; public IntPtr hStdInput; public IntPtr hStdOutput; public IntPtr hStdError;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct STARTUPINFOEX { public STARTUPINFO StartupInfo; public IntPtr lpAttributeList; }
    [StructLayout(LayoutKind.Sequential)]
    struct PROCESS_INFORMATION { public IntPtr hProcess; public IntPtr hThread; public int dwProcessId; public int dwThreadId; }
    [StructLayout(LayoutKind.Sequential)]
    struct SECURITY_CAPABILITIES { public IntPtr AppContainerSid; public IntPtr Capabilities; public int CapabilityCount; public int Reserved; }
    [StructLayout(LayoutKind.Sequential)]
    struct SID_AND_ATTRIBUTES { public IntPtr Sid; public int Attributes; }

    // Crée le profil (ou le retrouve) et rend son SID en texte.
    public static string Profile(string name)
    {
        IntPtr sid;
        int result = CreateAppContainerProfile(name, "Essai Alfred", "Essai du bac à sable des agents d'Alfred", IntPtr.Zero, 0, out sid);
        if (result == unchecked((int)0x800700B7)) result = DeriveAppContainerSidFromAppContainerName(name, out sid);
        if (result < 0) throw new Exception(String.Format("profil AppContainer refusé (0x{0:X8})", result));
        IntPtr text;
        ConvertSidToStringSidW(sid, out text);
        string value = Marshal.PtrToStringUni(text);
        LocalFree(text);
        return value;
    }

    // Lance la ligne de commande dans le conteneur ; rend le code de sortie, et la sortie dans output.
    // Code négatif : Windows a refusé de lancer le processus (-1260 : stratégie AppLocker / WDAC).
    public static int Run(string containerSid, bool internet, string commandLine, string cwd, int timeoutMs, out string output)
    {
        output = "";
        IntPtr sid; ConvertStringSidToSidW(containerSid, out sid);
        IntPtr internetSid = IntPtr.Zero;
        IntPtr capabilities = IntPtr.Zero;
        int capabilityCount = 0;
        if (internet)
        {
            ConvertStringSidToSidW("S-1-15-3-1", out internetSid);
            SID_AND_ATTRIBUTES capability = new SID_AND_ATTRIBUTES(); capability.Sid = internetSid; capability.Attributes = 4;
            capabilities = Marshal.AllocHGlobal(Marshal.SizeOf(typeof(SID_AND_ATTRIBUTES)));
            Marshal.StructureToPtr(capability, capabilities, false);
            capabilityCount = 1;
        }
        SECURITY_CAPABILITIES security = new SECURITY_CAPABILITIES();
        security.AppContainerSid = sid; security.Capabilities = capabilities; security.CapabilityCount = capabilityCount;
        IntPtr securityPointer = Marshal.AllocHGlobal(Marshal.SizeOf(typeof(SECURITY_CAPABILITIES)));
        Marshal.StructureToPtr(security, securityPointer, false);

        SECURITY_ATTRIBUTES attributes = new SECURITY_ATTRIBUTES();
        attributes.nLength = Marshal.SizeOf(typeof(SECURITY_ATTRIBUTES)); attributes.bInheritHandle = 1;
        IntPtr read, write;
        if (!CreatePipe(out read, out write, ref attributes, 0)) throw new Exception("tube impossible");
        SetHandleInformation(read, 1, 0);
        IntPtr handles = Marshal.AllocHGlobal(IntPtr.Size);
        Marshal.WriteIntPtr(handles, write);

        IntPtr size = IntPtr.Zero;
        InitializeProcThreadAttributeList(IntPtr.Zero, 2, 0, ref size);
        IntPtr list = Marshal.AllocHGlobal(size);
        InitializeProcThreadAttributeList(list, 2, 0, ref size);
        UpdateProcThreadAttribute(list, 0, (IntPtr)0x00020009, securityPointer, (IntPtr)Marshal.SizeOf(typeof(SECURITY_CAPABILITIES)), IntPtr.Zero, IntPtr.Zero);
        UpdateProcThreadAttribute(list, 0, (IntPtr)0x00020002, handles, (IntPtr)IntPtr.Size, IntPtr.Zero, IntPtr.Zero);

        STARTUPINFOEX startup = new STARTUPINFOEX();
        startup.StartupInfo.cb = Marshal.SizeOf(typeof(STARTUPINFOEX));
        startup.StartupInfo.dwFlags = 0x100;
        startup.StartupInfo.hStdOutput = write; startup.StartupInfo.hStdError = write;
        startup.lpAttributeList = list;
        PROCESS_INFORMATION information;
        bool created = CreateProcessW(null, new StringBuilder(commandLine), IntPtr.Zero, IntPtr.Zero, true, 0x00080000 | 0x08000000,
            IntPtr.Zero, cwd, ref startup, out information);
        int error = Marshal.GetLastWin32Error();
        CloseHandle(write);
        DeleteProcThreadAttributeList(list);
        Marshal.FreeHGlobal(list); Marshal.FreeHGlobal(handles); Marshal.FreeHGlobal(securityPointer);
        if (capabilities != IntPtr.Zero) Marshal.FreeHGlobal(capabilities);
        if (internetSid != IntPtr.Zero) LocalFree(internetSid);
        LocalFree(sid);
        if (!created) { CloseHandle(read); return -error; }

        FileStream stream = new FileStream(new SafeFileHandle(read, true), FileAccess.Read);
        StreamReader reader = new StreamReader(stream, Encoding.Default);
        string text = null;
        Thread thread = new Thread(delegate () { text = reader.ReadToEnd(); });
        thread.Start();
        uint code = 0;
        if (WaitForSingleObject(information.hProcess, (uint)timeoutMs) != 0)
        {
            TerminateProcess(information.hProcess, 1);
            code = 258;
        }
        else
        {
            GetExitCodeProcess(information.hProcess, out code);
        }
        thread.Join(5000);
        CloseHandle(information.hThread); CloseHandle(information.hProcess);
        output = text == null ? "" : text.Trim();
        return (int)code;
    }
}
"@

$lignes = New-Object System.Collections.Generic.List[object]
function Ligne([string] $etape, [string] $resultat, [string] $detail = '') {
    $lignes.Add([pscustomobject]@{ 'Étape' = $etape; 'Résultat' = $resultat; 'Détail' = $detail }) | Out-Null
    $couleur = switch ($resultat) { 'OK' { 'Green' } 'ÉCHEC' { 'Red' } default { 'Yellow' } }
    Write-Host ("{0,-62} {1}" -f $etape, $resultat) -ForegroundColor $couleur
}
function Raison([int] $code, [string] $sortie) {
    if ($code -eq -1260) { return 'bloqué par une stratégie (AppLocker / WDAC)' }
    if ($code -eq -5) { return 'accès refusé au lancement (stratégie ou EDR ?)' }
    if ($code -lt 0) { return "lancement refusé (erreur Windows $(-$code))" }
    return ("code {0} : {1}" -f $code, ($sortie -replace '\s+', ' ')).Trim()
}

Write-Host ''
Write-Host "Essai du bac à sable des agents d'Alfred (AppContainer)" -ForegroundColor Cyan
Write-Host ("Windows {0}, PowerShell {1}" -f [Environment]::OSVersion.Version, $PSVersionTable.PSVersion)
Write-Host ''

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if ($admin) {
    Ligne 'Lancé sans droits d''administrateur' 'ÉCHEC' 'relancez depuis un PowerShell ordinaire'
} else {
    Ligne 'Lancé sans droits d''administrateur' 'OK'
}

Add-Type -TypeDefinition $source -Language CSharp

$nom = 'Alfred.Essai.' + ([guid]::NewGuid().ToString('N').Substring(0, 12))
$racine = Join-Path $env:USERPROFILE ('AlfredEssaiConteneur-' + ([guid]::NewGuid().ToString('N').Substring(0, 8)))
$travail = Join-Path $racine 'travail'
$lecture = Join-Path $racine 'lecture'
$refuse = Join-Path $travail 'refuse'
$hors = Join-Path $racine 'hors'
$sid = $null
$cmd = Join-Path $env:SystemRoot 'System32\cmd.exe'
$curl = Join-Path $env:SystemRoot 'System32\curl.exe'
$rapport = Join-Path $env:TEMP ('essai-appcontainer-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.txt')

try {
    try {
        $sid = [AlfredConteneur]::Profile($nom)
        Ligne 'Profil AppContainer créé sans administrateur' 'OK' $sid
    } catch {
        Ligne 'Profil AppContainer créé sans administrateur' 'ÉCHEC' $_.Exception.Message
        throw
    }

    foreach ($dossier in @($travail, $lecture, $refuse, $hors)) { New-Item -ItemType Directory -Path $dossier -Force | Out-Null }
    Set-Content -Path (Join-Path $travail 'a.txt') -Value 'TRAVAIL'
    Set-Content -Path (Join-Path $lecture 'b.txt') -Value 'LECTURE'
    Set-Content -Path (Join-Path $refuse 'c.txt') -Value 'REFUSE'
    Set-Content -Path (Join-Path $hors 'd.txt') -Value 'HORS'

    # ACE du conteneur : modification, lecture et exécution, refus ; héritées par le contenu.
    $ace = @(
        @($travail, '/grant', "*${sid}:(OI)(CI)(M)"),
        @($lecture, '/grant', "*${sid}:(OI)(CI)(RX)"),
        @($refuse, '/deny', "*${sid}:(OI)(CI)(F)")
    )
    $aceOk = $true
    foreach ($a in $ace) {
        $sortie = & icacls $a[0] $a[1] $a[2] 2>&1
        if ($LASTEXITCODE -ne 0) { $aceOk = $false; $detail = "$($a[0]) : $sortie" }
    }
    if ($aceOk) { Ligne 'ACE posées sans administrateur (icacls)' 'OK' } else { Ligne 'ACE posées sans administrateur (icacls)' 'ÉCHEC' $detail }

    $sortie = ''
    $code = [AlfredConteneur]::Run($sid, $false, "`"$cmd`" /d /c type `"$travail\a.txt`"", $travail, 20000, [ref] $sortie)
    if ($code -eq 0 -and $sortie -match 'TRAVAIL') { Ligne 'Lecture permise dans le dossier accordé' 'OK' } else { Ligne 'Lecture permise dans le dossier accordé' 'ÉCHEC' (Raison $code $sortie) }

    $code = [AlfredConteneur]::Run($sid, $false, "`"$cmd`" /d /c type `"$lecture\b.txt`"", $travail, 20000, [ref] $sortie)
    if ($code -eq 0 -and $sortie -match 'LECTURE') { Ligne 'Lecture permise dans le dossier en lecture seule' 'OK' } else { Ligne 'Lecture permise dans le dossier en lecture seule' 'ÉCHEC' (Raison $code $sortie) }

    $code = [AlfredConteneur]::Run($sid, $false, "`"$cmd`" /d /c `"echo x> `"$lecture\w.txt`"`"", $travail, 20000, [ref] $sortie)
    if (-not (Test-Path (Join-Path $lecture 'w.txt'))) { Ligne 'Écriture refusée dans le dossier en lecture seule' 'OK' } else { Ligne 'Écriture refusée dans le dossier en lecture seule' 'ÉCHEC' 'le fichier a été écrit' }

    $code = [AlfredConteneur]::Run($sid, $false, "`"$cmd`" /d /c `"echo x> `"$travail\w.txt`"`"", $travail, 20000, [ref] $sortie)
    if (Test-Path (Join-Path $travail 'w.txt')) { Ligne 'Écriture permise dans le dossier accordé' 'OK' } else { Ligne 'Écriture permise dans le dossier accordé' 'ÉCHEC' (Raison $code $sortie) }

    $code = [AlfredConteneur]::Run($sid, $false, "`"$cmd`" /d /c type `"$refuse\c.txt`"", $travail, 20000, [ref] $sortie)
    if ($code -ne 0 -and $sortie -notmatch 'REFUSE') { Ligne 'Lecture refusée dans le dossier refusé' 'OK' } else {
        Ligne 'Lecture refusée dans le dossier refusé' 'ÉCHEC' (Raison $code $sortie)
        Ligne 'Liste d''accès du fichier refusé' 'INFO' ((& icacls (Join-Path $refuse 'c.txt') 2>&1 | Out-String) -replace '\s+', ' ')
        Write-Host (& icacls $refuse 2>&1 | Out-String)
        Write-Host (& icacls (Join-Path $refuse 'c.txt') 2>&1 | Out-String)
    }

    # Un shell enfant : un script de commandes qui relance cmd (chemins avec espaces compris).
    $lire = Join-Path $travail 'lire.cmd'
    Set-Content -Path $lire -Value "@`"$cmd`" /d /c type `"$refuse\c.txt`"" -Encoding Ascii
    $code = [AlfredConteneur]::Run($sid, $false, "`"$cmd`" /d /c `"$lire`"", $travail, 20000, [ref] $sortie)
    if ($code -ne 0 -and $sortie -notmatch 'REFUSE') { Ligne 'Lecture refusée aussi par un shell enfant' 'OK' } else { Ligne 'Lecture refusée aussi par un shell enfant' 'ÉCHEC' (Raison $code $sortie) }

    $code = [AlfredConteneur]::Run($sid, $false, "`"$cmd`" /d /c type `"$hors\d.txt`"", $travail, 20000, [ref] $sortie)
    if ($code -ne 0 -and $sortie -notmatch 'HORS') { Ligne 'Lecture refusée hors des dossiers accordés' 'OK' } else { Ligne 'Lecture refusée hors des dossiers accordés' 'ÉCHEC' (Raison $code $sortie) }

    if (Test-Path $curl) {
        $code = [AlfredConteneur]::Run($sid, $true, "`"$curl`" -s -m 15 -o NUL -w %{http_code} https://example.com", $travail, 30000, [ref] $sortie)
        if ($sortie -eq '200') { Ligne 'Accès à internet depuis le conteneur (internetClient)' 'OK' } else { Ligne 'Accès à internet depuis le conteneur (internetClient)' 'ÉCHEC' (Raison $code $sortie) }

        $ecoute = New-Object System.Net.Sockets.TcpListener([System.Net.IPAddress]::Loopback, 0)
        $ecoute.Start()
        $port = $ecoute.LocalEndpoint.Port
        $code = [AlfredConteneur]::Run($sid, $true, "`"$curl`" -s -m 5 http://127.0.0.1:$port/", $travail, 15000, [ref] $sortie)
        $joint = $ecoute.Pending()
        $ecoute.Stop()
        if ($joint) { Ligne 'Boucle locale, du conteneur vers ce poste (127.0.0.1)' 'OUVERTE' } else { Ligne 'Boucle locale, du conteneur vers ce poste (127.0.0.1)' 'FERMÉE' "curl $code" }
    } else {
        Ligne 'Accès à internet depuis le conteneur' 'NON ESSAYÉ' 'curl.exe absent'
    }

    # OpenCode : son programme réel (npm, scoop, bun ou autre), lu et lancé par le conteneur.
    $commande = Get-Command opencode -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($commande) {
        $exe = $commande.Source
        $installation = Split-Path $exe -Parent
        if ($exe -match '\.(cmd|ps1|bat)$') {
            $trouve = Get-ChildItem -Path (Join-Path $installation 'node_modules') -Recurse -Filter 'opencode.exe' -ErrorAction SilentlyContinue | Select-Object -First 1
            if ($trouve) { $exe = $trouve.FullName }
        }
        if ($exe -match '\\scoop\\') { $installation = ($exe -split '\\scoop\\')[0] + '\scoop' }
        elseif ($exe -match '\\.bun\\') { $installation = ($exe -split '\\.bun\\')[0] + '\.bun' }
        $sortieAce = & icacls $installation /grant "*${sid}:(OI)(CI)(RX)" 2>&1
        if ($LASTEXITCODE -eq 0) {
            Ligne 'ACE sur le dossier d''OpenCode' 'OK' $installation
            # Ses dossiers (données, réglages, état, cache) dans le dossier accordé, comme Alfred les accorde.
            $avant = @{}
            # Comme Alfred : profil, données, réglages, état, cache et temporaire dans le dossier accordé.
            foreach ($variable in 'XDG_DATA_HOME', 'XDG_CONFIG_HOME', 'XDG_STATE_HOME', 'XDG_CACHE_HOME', 'USERPROFILE', 'HOME', 'TEMP', 'TMP') {
                $avant[$variable] = [Environment]::GetEnvironmentVariable($variable)
                $dossierOc = Join-Path $travail ('opencode-' + $variable)
                New-Item -ItemType Directory -Path $dossierOc -Force | Out-Null
                [Environment]::SetEnvironmentVariable($variable, $dossierOc)
            }
            $code = [AlfredConteneur]::Run($sid, $true, "`"$exe`" --version", $travail, 60000, [ref] $sortie)
            foreach ($variable in $avant.Keys) { [Environment]::SetEnvironmentVariable($variable, $avant[$variable]) }
            if ($code -eq 0) { Ligne 'OpenCode démarre dans le conteneur (--version)' 'OK' $sortie } else { Ligne 'OpenCode démarre dans le conteneur (--version)' 'ÉCHEC' (Raison $code $sortie); Write-Host $sortie }
            & icacls $installation /remove:g "*$sid" 2>&1 | Out-Null
        } else {
            Ligne 'ACE sur le dossier d''OpenCode' 'ÉCHEC' "$installation : $sortieAce"
        }
    } else {
        Ligne 'OpenCode démarre dans le conteneur' 'NON ESSAYÉ' 'opencode introuvable dans le PATH'
    }
} catch {
    Ligne 'Essai interrompu' 'ÉCHEC' $_.Exception.Message
} finally {
    # Nettoyage : ACE, dossiers, profil.
    if ($sid) {
        foreach ($dossier in @($refuse, $lecture, $travail)) {
            if (Test-Path $dossier) { & icacls $dossier /remove:g "*$sid" /remove:d "*$sid" 2>&1 | Out-Null }
        }
    }
    if (Test-Path $racine) { Remove-Item -Recurse -Force $racine -ErrorAction SilentlyContinue }
    if ($sid) { [AlfredConteneur]::DeleteAppContainerProfile($nom) | Out-Null }
    $propre = -not (Test-Path $racine)
    if ($propre) { Ligne 'Nettoyage (ACE, dossiers, profil)' 'OK' } else { Ligne 'Nettoyage (ACE, dossiers, profil)' 'ÉCHEC' $racine }
}

$texte = ($lignes | Format-Table -AutoSize -Wrap | Out-String -Width 200)
$entete = "Essai AppContainer d'Alfred - Windows {0} - PowerShell {1} - {2}" -f [Environment]::OSVersion.Version, $PSVersionTable.PSVersion, (Get-Date -Format 'yyyy-MM-dd HH:mm')
Set-Content -Path $rapport -Value ($entete + "`r`n" + $texte) -Encoding UTF8
Write-Host ''
Write-Host $texte
Write-Host "Tableau enregistré dans : $rapport" -ForegroundColor Cyan
Write-Host 'Renvoyez ce tableau (ou ce fichier) tel quel.'

if ($CI) {
    $echecs = @($lignes | Where-Object { $_.'Résultat' -eq 'ÉCHEC' -and $_.'Étape' -notlike 'Lancé sans droits*' })
    if ($echecs.Count -gt 0) { exit 1 }
}
