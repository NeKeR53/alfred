<#
.SYNOPSIS
  Essai autonome du bac à sable Windows des agents d'Alfred (jeton restreint), sans droits d'administrateur.

.DESCRIPTION
  À lancer sur le poste à vérifier (poste d'entreprise : AppLocker, WDAC, EDR), depuis un PowerShell ordinaire, jamais
  « en tant qu'administrateur » :

      powershell -NoProfile -ExecutionPolicy Bypass -File .\essai-bac-a-sable.ps1

  Le script fait ce qu'Alfred fait pour un agent OpenCode limité :
    1. il tire un SID d'agent au hasard (S-1-9-1446-…) ;
    2. il crée des dossiers de test dans votre dossier personnel : accordé en lecture-écriture, accordé en lecture
       seule, refusé (placé dans le dossier accordé, comme un skill refusé dans l'espace), et un dossier hors accès ;
    3. il pose les autorisations du SID (le dossier refusé perd l'héritage et l'accès du SID) ;
    4. il lance des processus avec un jeton restreint à ce SID, à Utilisateurs, à Tout le monde et à RESTRICTED, sans
       le groupe Administrateurs : cmd, un shell enfant, PowerShell, curl, et OpenCode s'il est installé (sa version,
       son client HTTPS, son serveur joint sur la boucle locale) ;
    5. il affiche un tableau OK / ÉCHEC, l'écrit dans un fichier texte, puis nettoie tout (autorisations, dossiers).

  Rien n'est envoyé ailleurs. Renvoyez le tableau (ou le fichier dont le chemin s'affiche à la fin).

.PARAMETER CI
  Pour la CI (runner administrateur) : la ligne « sans droits d'administrateur » ne compte pas, et le script sort en
  erreur si une autre ligne est en ÉCHEC.
#>
param([switch] $CI)

# Les erreurs des programmes (icacls) sont lues dans leur sortie ; celles de .NET passent par try/catch.
$ErrorActionPreference = 'Continue'

# C# 5 : Windows PowerShell 5.1 compile avec le compilateur du .NET Framework.
$source = @"
using System;
using System.IO;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using Microsoft.Win32.SafeHandles;

public static class AlfredAgent
{
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool ConvertStringSidToSidW(string text, out IntPtr sid);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern IntPtr LocalFree(IntPtr memory);
    [DllImport("kernel32.dll")]
    static extern IntPtr GetCurrentProcess();
    [DllImport("kernel32.dll")]
    static extern uint GetCurrentThreadId();
    [DllImport("advapi32.dll", SetLastError = true)]
    static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);
    [DllImport("advapi32.dll", SetLastError = true)]
    static extern bool CreateRestrictedToken(IntPtr existing, uint flags, uint disableCount, SID_AND_ATTRIBUTES[] disable,
        uint deleteCount, IntPtr privileges, uint restrictCount, SID_AND_ATTRIBUTES[] restrict, out IntPtr token);
    [DllImport("advapi32.dll", SetLastError = true)]
    static extern bool GetTokenInformation(IntPtr token, int type, IntPtr buffer, int size, out int needed);
    [DllImport("advapi32.dll", SetLastError = true)]
    static extern bool SetTokenInformation(IntPtr token, int type, IntPtr buffer, int size);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode)]
    static extern int SetEntriesInAclW(int count, EXPLICIT_ACCESS[] entries, IntPtr oldAcl, out IntPtr newAcl);
    [DllImport("advapi32.dll")]
    static extern int GetSecurityInfo(IntPtr handle, int type, int information, IntPtr owner, IntPtr group, out IntPtr dacl, IntPtr sacl, out IntPtr descriptor);
    [DllImport("advapi32.dll")]
    static extern int SetSecurityInfo(IntPtr handle, int type, int information, IntPtr owner, IntPtr group, IntPtr dacl, IntPtr sacl);
    [DllImport("user32.dll")]
    static extern IntPtr GetProcessWindowStation();
    [DllImport("user32.dll")]
    static extern IntPtr GetThreadDesktop(uint thread);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode)]
    static extern int GetNamedSecurityInfoW(string name, int type, int information, IntPtr owner, IntPtr group, out IntPtr dacl, IntPtr sacl, out IntPtr descriptor);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode)]
    static extern int SetNamedSecurityInfoW(string name, int type, uint information, IntPtr owner, IntPtr group, IntPtr dacl, IntPtr sacl);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool GetFileSecurityW(string path, int information, IntPtr descriptor, int size, out int needed);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool SetFileSecurityW(string path, int information, IntPtr descriptor);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool ConvertSecurityDescriptorToStringSecurityDescriptorW(IntPtr descriptor, int revision, int information, out IntPtr text, IntPtr size);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool ConvertStringSecurityDescriptorToSecurityDescriptorW(string text, int revision, out IntPtr descriptor, IntPtr size);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool InitializeProcThreadAttributeList(IntPtr list, int count, int flags, ref IntPtr size);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool UpdateProcThreadAttribute(IntPtr list, uint flags, IntPtr attribute, IntPtr value, IntPtr size, IntPtr previous, IntPtr returned);
    [DllImport("kernel32.dll")]
    static extern void DeleteProcThreadAttributeList(IntPtr list);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool CreatePipe(out IntPtr read, out IntPtr write, ref SECURITY_ATTRIBUTES attributes, int size);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr CreateFileW(string name, uint access, uint share, ref SECURITY_ATTRIBUTES attributes, uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool SetHandleInformation(IntPtr handle, int mask, int flags);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern uint WaitForSingleObject(IntPtr handle, uint milliseconds);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool GetExitCodeProcess(IntPtr process, out uint code);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern uint ResumeThread(IntPtr thread);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr CreateJobObjectW(IntPtr attributes, string name);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool SetInformationJobObject(IntPtr job, int type, ref JOBOBJECT_EXTENDED_LIMIT_INFORMATION info, int size);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool AssignProcessToJobObject(IntPtr job, IntPtr process);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool TerminateJobObject(IntPtr job, uint code);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateProcessAsUserW(IntPtr token, string application, StringBuilder commandLine, IntPtr processAttributes, IntPtr threadAttributes,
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
    struct SID_AND_ATTRIBUTES { public IntPtr Sid; public int Attributes; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct TRUSTEE { public IntPtr pMultipleTrustee; public int MultipleTrusteeOperation; public int TrusteeForm; public int TrusteeType; public IntPtr ptstrName; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct EXPLICIT_ACCESS { public uint grfAccessPermissions; public int grfAccessMode; public uint grfInheritance; public TRUSTEE Trustee; }
    [StructLayout(LayoutKind.Sequential)]
    struct IO_COUNTERS { public ulong a, b, c, d, e, f; }
    [StructLayout(LayoutKind.Sequential)]
    struct JOBOBJECT_BASIC_LIMIT_INFORMATION
    {
        public long PerProcessUserTimeLimit; public long PerJobUserTimeLimit; public uint LimitFlags; public UIntPtr MinimumWorkingSetSize;
        public UIntPtr MaximumWorkingSetSize; public uint ActiveProcessLimit; public UIntPtr Affinity; public uint PriorityClass; public uint SchedulingClass;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct JOBOBJECT_EXTENDED_LIMIT_INFORMATION
    {
        public JOBOBJECT_BASIC_LIMIT_INFORMATION BasicLimitInformation; public IO_COUNTERS IoInfo; public UIntPtr ProcessMemoryLimit;
        public UIntPtr JobMemoryLimit; public UIntPtr PeakProcessMemoryUsed; public UIntPtr PeakJobMemoryUsed;
    }

    static IntPtr Sid(string text)
    {
        IntPtr sid;
        if (!ConvertStringSidToSidW(text, out sid)) throw new Exception("SID invalide " + text);
        return sid;
    }

    static EXPLICIT_ACCESS Entry(IntPtr sid, int mode, uint rights)
    {
        EXPLICIT_ACCESS entry = new EXPLICIT_ACCESS();
        entry.grfAccessPermissions = rights; entry.grfAccessMode = mode; entry.grfInheritance = 0;
        entry.Trustee.TrusteeForm = 0; entry.Trustee.ptstrName = sid;
        return entry;
    }

    // Donne (ou retire) au SID l'accès à la station et au bureau de cette session : sans lui, un processus au jeton
    // restreint meurt à l'initialisation (0xC0000142). Rend "" ou ce qui a échoué.
    public static string Desktop(string agent, bool grant)
    {
        IntPtr sid = Sid(agent);
        string failures = "";
        IntPtr[] handles = { GetProcessWindowStation(), GetThreadDesktop(GetCurrentThreadId()) };
        uint[] rights = { 0x037F, 0x01FF };
        for (int i = 0; i < 2; i++)
        {
            IntPtr dacl, descriptor, updated;
            int error = GetSecurityInfo(handles[i], 7, 4, IntPtr.Zero, IntPtr.Zero, out dacl, IntPtr.Zero, out descriptor);
            if (error != 0) { failures += " lecture " + error; continue; }
            error = SetEntriesInAclW(1, new EXPLICIT_ACCESS[] { Entry(sid, grant ? 1 : 4, rights[i]) }, dacl, out updated);
            if (error == 0) { error = SetSecurityInfo(handles[i], 7, 4, IntPtr.Zero, IntPtr.Zero, updated, IntPtr.Zero); LocalFree(updated); }
            if (error != 0) failures += " écriture " + error;
            LocalFree(descriptor);
        }
        LocalFree(sid);
        return failures.Trim();
    }

    // Le jeton de l'agent : le vôtre, sans privilège, Administrateurs en refus seulement, restreint au SID de l'agent,
    // à Utilisateurs, à Tout le monde et à RESTRICTED ; sa liste d'accès par défaut donne tout au SID de l'agent.
    public static IntPtr Token(string agent)
    {
        IntPtr token, restricted;
        if (!OpenProcessToken(GetCurrentProcess(), 0xF01FF, out token)) throw new Exception("jeton illisible (erreur " + Marshal.GetLastWin32Error() + ")");
        IntPtr agentSid = Sid(agent);
        SID_AND_ATTRIBUTES[] disable = { new SID_AND_ATTRIBUTES() };
        disable[0].Sid = Sid("S-1-5-32-544");
        string[] fixedSids = { "S-1-5-32-545", "S-1-1-0", "S-1-5-12" };
        SID_AND_ATTRIBUTES[] restrict = new SID_AND_ATTRIBUTES[4];
        restrict[0].Sid = agentSid;
        for (int i = 0; i < 3; i++) restrict[i + 1].Sid = Sid(fixedSids[i]);
        bool created = CreateRestrictedToken(token, 1, 1, disable, 0, IntPtr.Zero, 4, restrict, out restricted);
        int error = Marshal.GetLastWin32Error();
        CloseHandle(token);
        if (!created) throw new Exception("jeton restreint impossible (erreur " + error + ")");
        int size;
        GetTokenInformation(restricted, 6, IntPtr.Zero, 0, out size);
        IntPtr buffer = Marshal.AllocHGlobal(Math.Max(size, 16));
        if (!GetTokenInformation(restricted, 6, buffer, Math.Max(size, 16), out size)) throw new Exception("liste par défaut illisible");
        IntPtr updated;
        error = SetEntriesInAclW(1, new EXPLICIT_ACCESS[] { Entry(agentSid, 1, 0x10000000) }, Marshal.ReadIntPtr(buffer), out updated);
        if (error != 0) throw new Exception("liste par défaut impossible (erreur " + error + ")");
        IntPtr value = Marshal.AllocHGlobal(IntPtr.Size);
        Marshal.WriteIntPtr(value, updated);
        bool set = SetTokenInformation(restricted, 6, value, IntPtr.Size);
        error = Marshal.GetLastWin32Error();
        Marshal.FreeHGlobal(value); Marshal.FreeHGlobal(buffer); LocalFree(updated);
        if (!set) throw new Exception("liste par défaut refusée (erreur " + error + ")");
        return restricted;
    }

    public static void Close(IntPtr handle) { CloseHandle(handle); }

    // Donne au SID ces droits sur ce dossier et son contenu (hérités), ou les lui retire (rights = 0). protect : la
    // liste ne prend plus rien du dossier parent. Rend 0 ou l'erreur Windows. (icacls ne connaît pas un SID S-1-9.)
    public static int Access(string path, string agent, uint rights, bool protect)
    {
        IntPtr sid = Sid(agent);
        IntPtr dacl, descriptor, updated;
        int error = GetNamedSecurityInfoW(path, 1, 4, IntPtr.Zero, IntPtr.Zero, out dacl, IntPtr.Zero, out descriptor);
        if (error != 0) { LocalFree(sid); return error; }
        EXPLICIT_ACCESS entry = Entry(sid, rights == 0 ? 4 : 1, rights);
        entry.grfInheritance = 3;
        error = SetEntriesInAclW(1, new EXPLICIT_ACCESS[] { entry }, dacl, out updated);
        if (error == 0)
        {
            error = SetNamedSecurityInfoW(path, 1, protect ? 0x80000004u : 4u, IntPtr.Zero, IntPtr.Zero, updated, IntPtr.Zero);
            LocalFree(updated);
        }
        LocalFree(descriptor); LocalFree(sid);
        return error;
    }

    // Liste d'accès d'un dossier, en SDDL (DACL seule).
    public static string Dacl(string path)
    {
        int size;
        GetFileSecurityW(path, 4, IntPtr.Zero, 0, out size);
        IntPtr descriptor = Marshal.AllocHGlobal(Math.Max(size, 16));
        try
        {
            if (!GetFileSecurityW(path, 4, descriptor, Math.Max(size, 16), out size)) throw new Exception("liste illisible (erreur " + Marshal.GetLastWin32Error() + ")");
            IntPtr text;
            ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor, 1, 4, out text, IntPtr.Zero);
            string value = Marshal.PtrToStringUni(text);
            LocalFree(text);
            return value;
        }
        finally { Marshal.FreeHGlobal(descriptor); }
    }

    // Pose cette liste sur ce dossier seul, sans la propager au contenu (icacls parcourrait tout le profil).
    public static void SetDacl(string path, string sddl)
    {
        IntPtr descriptor;
        if (!ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl, 1, out descriptor, IntPtr.Zero)) throw new Exception("SDDL invalide");
        bool set = SetFileSecurityW(path, 4, descriptor);
        int error = Marshal.GetLastWin32Error();
        LocalFree(descriptor);
        if (!set) throw new Exception("liste refusée (erreur " + error + ")");
    }

    // Ajoute au SID, sur ce dossier seul, la traversée et la lecture des attributs ; rend la liste d'origine.
    public static string Traverse(string path, string agent)
    {
        string original = Dacl(path);
        SetDacl(path, Regex.Replace(original, "^D:([A-Z]*)", "D:`$1(A;;0x1000a0;;;" + agent + ")"));
        return original;
    }

    // Lance la ligne de commande avec ce jeton ; rend le code de sortie, et la sortie dans output. Si port > 0, attend
    // qu'un serveur réponde en HTTP sur ce port de la boucle locale, puis arrête tout : la sortie dit alors sa réponse.
    // Code négatif : Windows a refusé de lancer le processus (-1260 : stratégie AppLocker / WDAC).
    public static int Run(IntPtr token, string commandLine, string cwd, int timeoutMs, int port, out string output)
    {
        output = "";
        SECURITY_ATTRIBUTES attributes = new SECURITY_ATTRIBUTES();
        attributes.nLength = Marshal.SizeOf(typeof(SECURITY_ATTRIBUTES)); attributes.bInheritHandle = 1;
        IntPtr read, write;
        if (!CreatePipe(out read, out write, ref attributes, 0)) throw new Exception("tube impossible");
        SetHandleInformation(read, 1, 0);
        IntPtr input = CreateFileW("NUL", 0x80000000, 3, ref attributes, 3, 0, IntPtr.Zero);
        IntPtr handles = Marshal.AllocHGlobal(IntPtr.Size * 2);
        Marshal.WriteIntPtr(handles, 0, input);
        Marshal.WriteIntPtr(handles, IntPtr.Size, write);

        IntPtr size = IntPtr.Zero;
        InitializeProcThreadAttributeList(IntPtr.Zero, 1, 0, ref size);
        IntPtr list = Marshal.AllocHGlobal(size);
        InitializeProcThreadAttributeList(list, 1, 0, ref size);
        UpdateProcThreadAttribute(list, 0, (IntPtr)0x00020002, handles, (IntPtr)(IntPtr.Size * 2), IntPtr.Zero, IntPtr.Zero);

        STARTUPINFOEX startup = new STARTUPINFOEX();
        startup.StartupInfo.cb = Marshal.SizeOf(typeof(STARTUPINFOEX));
        startup.StartupInfo.dwFlags = 0x100;
        startup.StartupInfo.hStdInput = input; startup.StartupInfo.hStdOutput = write; startup.StartupInfo.hStdError = write;
        startup.lpAttributeList = list;
        PROCESS_INFORMATION information;
        // Suspendu, le temps de le mettre dans un job qui arrête aussi ses enfants ; sans fenêtre.
        bool created = CreateProcessAsUserW(token, null, new StringBuilder(commandLine), IntPtr.Zero, IntPtr.Zero, true,
            0x00080000 | 0x08000000 | 0x00000004, IntPtr.Zero, cwd, ref startup, out information);
        int error = Marshal.GetLastWin32Error();
        CloseHandle(write); CloseHandle(input);
        DeleteProcThreadAttributeList(list);
        Marshal.FreeHGlobal(list); Marshal.FreeHGlobal(handles);
        if (!created) { CloseHandle(read); return -error; }

        IntPtr job = CreateJobObjectW(IntPtr.Zero, null);
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits = new JOBOBJECT_EXTENDED_LIMIT_INFORMATION();
        limits.BasicLimitInformation.LimitFlags = 0x2000;
        SetInformationJobObject(job, 9, ref limits, Marshal.SizeOf(typeof(JOBOBJECT_EXTENDED_LIMIT_INFORMATION)));
        AssignProcessToJobObject(job, information.hProcess);
        ResumeThread(information.hThread);

        FileStream stream = new FileStream(new SafeFileHandle(read, true), FileAccess.Read);
        StreamReader reader = new StreamReader(stream, Encoding.Default);
        StringBuilder text = new StringBuilder();
        Thread thread = new Thread(delegate () {
            try { string line; while ((line = reader.ReadLine()) != null) lock (text) text.AppendLine(line); } catch (Exception) { }
        });
        thread.IsBackground = true;
        thread.Start();
        uint code = 0;
        if (port > 0)
        {
            string answer = null;
            DateTime end = DateTime.Now.AddMilliseconds(timeoutMs);
            while (answer == null && DateTime.Now < end && WaitForSingleObject(information.hProcess, 200) != 0)
            {
                try
                {
                    using (TcpClient client = new TcpClient("127.0.0.1", port))
                    {
                        NetworkStream net = client.GetStream();
                        byte[] request = Encoding.ASCII.GetBytes("GET / HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n");
                        net.Write(request, 0, request.Length);
                        string first = new StreamReader(net, Encoding.ASCII).ReadLine();
                        if (first != null && first.StartsWith("HTTP/")) answer = first;
                    }
                }
                catch (Exception) { }
            }
            code = answer != null ? 0u : 1u;
            TerminateJobObject(job, 1);
            WaitForSingleObject(information.hProcess, 5000);
            thread.Join(3000);
            lock (text) output = (answer != null ? answer : "pas de réponse HTTP") + " | " + text.ToString().Trim();
        }
        else
        {
            if (WaitForSingleObject(information.hProcess, (uint)timeoutMs) != 0) { TerminateJobObject(job, 1); code = 258; }
            else GetExitCodeProcess(information.hProcess, out code);
            thread.Join(5000);
            lock (text) output = text.ToString().Trim();
        }
        CloseHandle(job); CloseHandle(information.hThread); CloseHandle(information.hProcess);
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
Write-Host "Essai du bac à sable des agents d'Alfred (jeton restreint)" -ForegroundColor Cyan
Write-Host ("Windows {0}, PowerShell {1}" -f [Environment]::OSVersion.Version, $PSVersionTable.PSVersion)
Write-Host ''

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if ($admin) {
    Ligne 'Lancé sans droits d''administrateur' 'ÉCHEC' 'relancez depuis un PowerShell ordinaire'
} else {
    Ligne 'Lancé sans droits d''administrateur' 'OK'
}

Add-Type -TypeDefinition $source -Language CSharp

$hasard = New-Object byte[] 16
[Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($hasard)
$sid = 'S-1-9-1446-' + ((0..3 | ForEach-Object { [BitConverter]::ToUInt32($hasard, $_ * 4) }) -join '-')
$racine = Join-Path $env:USERPROFILE ('AlfredEssaiAgent-' + ([guid]::NewGuid().ToString('N').Substring(0, 8)))
$travail = Join-Path $racine 'travail'
$lecture = Join-Path $racine 'lecture'
$refuse = Join-Path $travail 'refuse'
$hors = Join-Path $racine 'hors'
$temp = Join-Path $travail 'temp'
$cmd = Join-Path $env:SystemRoot 'System32\cmd.exe'
$powershell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
$curl = Join-Path $env:SystemRoot 'System32\curl.exe'
$dessus = @{}
$installation = $null
$jeton = [IntPtr]::Zero
$bureau = $false
$rapport = Join-Path $env:TEMP ('essai-bac-a-sable-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.txt')
# Les variables que reçoit l'agent, comme Alfred les lui donne : temporaire et dossiers d'OpenCode dans le dossier
# accordé, commandes par PowerShell.
$variables = [ordered]@{ TEMP = $temp; TMP = $temp; TMPDIR = $temp; SHELL = $powershell }
foreach ($nom in 'XDG_DATA_HOME', 'XDG_CONFIG_HOME', 'XDG_STATE_HOME', 'XDG_CACHE_HOME') { $variables[$nom] = Join-Path $travail ('opencode-' + $nom) }
$avant = @{}

# La traversée sur les dossiers au-dessus, seulement dans votre profil (OpenCode résout ses chemins dossier par dossier).
function Dessus([string] $chemin) {
    $parent = Split-Path $chemin -Parent
    while ($parent -and $parent.StartsWith($env:USERPROFILE, [StringComparison]::OrdinalIgnoreCase)) {
        if (-not $dessus.ContainsKey($parent)) { $dessus[$parent] = [AlfredAgent]::Traverse($parent, $sid) }
        $parent = Split-Path $parent -Parent
    }
}
function Lancer([string] $ligne, [int] $delai = 20000, [int] $port = 0) {
    $sortie = ''
    $code = [AlfredAgent]::Run($jeton, $ligne, $travail, $delai, $port, [ref] $sortie)
    return @($code, $sortie)
}

try {
    foreach ($dossier in @($travail, $lecture, $refuse, $hors, $temp) + @($variables.Values | Where-Object { $_ -like "$travail*" })) {
        New-Item -ItemType Directory -Path $dossier -Force | Out-Null
    }
    Set-Content -Path (Join-Path $travail 'a.txt') -Value 'TRAVAIL'
    Set-Content -Path (Join-Path $lecture 'b.txt') -Value 'LECTURE'
    Set-Content -Path (Join-Path $refuse 'c.txt') -Value 'REFUSE'
    Set-Content -Path (Join-Path $hors 'd.txt') -Value 'HORS'

    # Autorisations du SID : modification, lecture et exécution, héritées par le contenu. Le dossier refusé perd
    # l'héritage (ses autorisations héritées deviennent les siennes) puis celle du SID : il reste refusé même si le
    # dossier accordé change.
    $detail = ''
    $erreur = [AlfredAgent]::Access($travail, $sid, 0x1301BF, $false)
    if ($erreur) { $detail += "$travail : erreur Windows $erreur " }
    $erreur = [AlfredAgent]::Access($lecture, $sid, 0x1200A9, $false)
    if ($erreur) { $detail += "$lecture : erreur Windows $erreur " }
    $sortie = & icacls $refuse /inheritance:d 2>&1
    if ($LASTEXITCODE -ne 0) { $detail += "$refuse : $sortie " }
    $erreur = [AlfredAgent]::Access($refuse, $sid, 0, $true)
    if ($erreur) { $detail += "$refuse : erreur Windows $erreur " }
    try { Dessus $travail; Dessus $lecture } catch { $detail += "traversée : $($_.Exception.Message)" }
    if (-not $detail) { Ligne 'Autorisations posées sans administrateur' 'OK' } else { Ligne 'Autorisations posées sans administrateur' 'ÉCHEC' $detail }

    $erreur = [AlfredAgent]::Desktop($sid, $true)
    $bureau = $true
    if (-not $erreur) { Ligne 'Station et bureau ouverts au SID de l''agent' 'OK' } else { Ligne 'Station et bureau ouverts au SID de l''agent' 'ÉCHEC' $erreur }

    try {
        $jeton = [AlfredAgent]::Token($sid)
        Ligne 'Jeton restreint créé, sans Administrateurs' 'OK' $sid
    } catch {
        Ligne 'Jeton restreint créé, sans Administrateurs' 'ÉCHEC' $_.Exception.Message
        throw
    }
    foreach ($nom in $variables.Keys) { $avant[$nom] = [Environment]::GetEnvironmentVariable($nom); [Environment]::SetEnvironmentVariable($nom, $variables[$nom]) }

    $code, $sortie = Lancer "`"$cmd`" /d /c type `"$travail\a.txt`""
    if ($code -eq 0 -and $sortie -match 'TRAVAIL') { Ligne 'Lecture permise dans le dossier accordé' 'OK' } else { Ligne 'Lecture permise dans le dossier accordé' 'ÉCHEC' (Raison $code $sortie) }

    $code, $sortie = Lancer "`"$cmd`" /d /c type `"$lecture\b.txt`""
    if ($code -eq 0 -and $sortie -match 'LECTURE') { Ligne 'Lecture permise dans le dossier en lecture seule' 'OK' } else { Ligne 'Lecture permise dans le dossier en lecture seule' 'ÉCHEC' (Raison $code $sortie) }

    $code, $sortie = Lancer "`"$cmd`" /d /c `"echo x> `"$lecture\w.txt`"`""
    if (-not (Test-Path (Join-Path $lecture 'w.txt'))) { Ligne 'Écriture refusée dans le dossier en lecture seule' 'OK' } else { Ligne 'Écriture refusée dans le dossier en lecture seule' 'ÉCHEC' 'le fichier a été écrit' }

    $code, $sortie = Lancer "`"$cmd`" /d /c `"echo x> `"$travail\w.txt`"`""
    if (Test-Path (Join-Path $travail 'w.txt')) { Ligne 'Écriture permise dans le dossier accordé' 'OK' } else { Ligne 'Écriture permise dans le dossier accordé' 'ÉCHEC' (Raison $code $sortie) }

    $code, $sortie = Lancer "`"$cmd`" /d /c type `"$refuse\c.txt`""
    if ($code -ne 0 -and $sortie -notmatch 'REFUSE') { Ligne 'Lecture refusée dans le dossier refusé' 'OK' } else {
        Ligne 'Lecture refusée dans le dossier refusé' 'ÉCHEC' (Raison $code $sortie)
        Write-Host (& icacls $refuse 2>&1 | Out-String)
    }

    $code, $sortie = Lancer "`"$cmd`" /d /c `"echo x> `"$refuse\w.txt`"`""
    if (-not (Test-Path (Join-Path $refuse 'w.txt'))) { Ligne 'Écriture refusée dans le dossier refusé' 'OK' } else { Ligne 'Écriture refusée dans le dossier refusé' 'ÉCHEC' 'le fichier a été écrit' }

    $code, $sortie = Lancer "`"$cmd`" /d /c type `"$hors\d.txt`""
    if ($code -ne 0 -and $sortie -notmatch 'HORS') { Ligne 'Lecture refusée hors des dossiers accordés' 'OK' } else { Ligne 'Lecture refusée hors des dossiers accordés' 'ÉCHEC' (Raison $code $sortie) }

    # Un shell enfant : un script de commandes qui relance cmd (chemins avec espaces compris).
    $lire = Join-Path $travail 'lire.cmd'
    Set-Content -Path $lire -Value "@`"$cmd`" /d /c type `"$refuse\c.txt`"" -Encoding Ascii
    $code, $sortie = Lancer "`"$cmd`" /d /c `"$lire`""
    if ($code -ne 0 -and $sortie -notmatch 'REFUSE') { Ligne 'Lecture refusée aussi par un shell enfant' 'OK' } else { Ligne 'Lecture refusée aussi par un shell enfant' 'ÉCHEC' (Raison $code $sortie) }

    # PowerShell : le shell des commandes d'OpenCode sous Windows.
    $code, $sortie = Lancer "`"$powershell`" -NoLogo -NoProfile -NonInteractive -Command `"Get-Content -LiteralPath '$travail\a.txt'; try { Get-Content -LiteralPath '$refuse\c.txt' -ErrorAction Stop } catch { 'REFUS' }`"" 60000
    if ($sortie -match 'TRAVAIL' -and $sortie -match 'REFUS' -and $sortie -notmatch 'REFUSE') { Ligne 'PowerShell lit l''accordé et pas le refusé' 'OK' } else { Ligne 'PowerShell lit l''accordé et pas le refusé' 'ÉCHEC' (Raison $code $sortie) }

    # Internet par Windows (Schannel) : ce que les commandes de l'agent utilisent (curl, Invoke-WebRequest). Mesuré,
    # sans compter dans le résultat : le modèle se joint par OpenCode (plus bas).
    if (Test-Path $curl) {
        foreach ($essai in @(@('HTTP', 'http://example.com'), @('HTTPS', 'https://example.com'), @('HTTPS sans révocation', '--ssl-no-revoke https://example.com'))) {
            $code, $sortie = Lancer "`"$curl`" -sS -m 15 -o NUL -w %{http_code} $($essai[1])" 30000
            if ($sortie -match '200') { Ligne "Internet par curl ($($essai[0]))" 'OK' } else { Ligne "Internet par curl ($($essai[0]))" 'REFUSÉ' (Raison $code $sortie) }
        }
    }
    $code, $sortie = Lancer "`"$powershell`" -NoLogo -NoProfile -NonInteractive -Command `"(Invoke-WebRequest -UseBasicParsing -TimeoutSec 15 https://example.com).StatusCode`"" 60000
    if ($sortie -match '200') { Ligne 'Internet par PowerShell (HTTPS)' 'OK' } else { Ligne 'Internet par PowerShell (HTTPS)' 'REFUSÉ' (Raison $code $sortie) }

    # OpenCode : son programme réel (npm, scoop, bun ou autre), lu et lancé par l'agent ; puis son serveur, joint sur la
    # boucle locale comme Alfred le joint.
    $commande = Get-Command opencode -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($env:OPENCODE_EXE -and (Test-Path $env:OPENCODE_EXE)) { $exe = $env:OPENCODE_EXE } elseif ($commande) { $exe = $commande.Source } else { $exe = $null }
    if ($exe) {
        if ($exe -match '\.(cmd|ps1|bat)$') {
            $trouve = Get-ChildItem -Path (Join-Path (Split-Path $exe -Parent) 'node_modules') -Recurse -Filter 'opencode.exe' -ErrorAction SilentlyContinue | Select-Object -First 1
            if ($trouve) { $exe = $trouve.FullName }
        }
        $installation = Split-Path $exe -Parent
        if ($exe -match '\\scoop\\') { $installation = ($exe -split '\\scoop\\')[0] + '\scoop' }
        elseif ($exe -match '\\.bun\\') { $installation = ($exe -split '\\.bun\\')[0] + '\.bun' }
        elseif ($exe -match '\\node_modules\\') { $installation = ($exe -split '\\node_modules\\')[0] + '\node_modules' }
        $erreur = [AlfredAgent]::Access($installation, $sid, 0x1200A9, $false)
        if (-not $erreur) {
            try { Dessus $installation } catch { }
            Ligne 'Autorisation sur le dossier d''OpenCode' 'OK' $installation
            $code, $sortie = Lancer "`"$exe`" --version" 60000
            if ($code -eq 0) { Ligne 'OpenCode démarre (--version)' 'OK' $sortie } else { Ligne 'OpenCode démarre (--version)' 'ÉCHEC' (Raison $code $sortie) }
            # Le client HTTPS d'OpenCode (Bun), celui qui joint le modèle : son moteur, lancé tel quel (BUN_BE_BUN).
            [Environment]::SetEnvironmentVariable('BUN_BE_BUN', '1')
            $code, $sortie = Lancer "`"$exe`" -e `"fetch('https://example.com').then(r => console.log('statut', r.status), e => console.log('erreur', e.message))`"" 60000
            [Environment]::SetEnvironmentVariable('BUN_BE_BUN', $null)
            if ($sortie -match 'statut 200') { Ligne 'OpenCode joint internet en HTTPS (Bun)' 'OK' } else { Ligne 'OpenCode joint internet en HTTPS (Bun)' 'ÉCHEC' (Raison $code $sortie) }
            $ecoute = New-Object System.Net.Sockets.TcpListener([System.Net.IPAddress]::Loopback, 0)
            $ecoute.Start(); $port = $ecoute.LocalEndpoint.Port; $ecoute.Stop()
            $debut = Get-Date
            $code, $sortie = Lancer "`"$exe`" serve --hostname 127.0.0.1 --port $port" 60000 $port
            $ms = [int]((Get-Date) - $debut).TotalMilliseconds
            if ($code -eq 0) { Ligne 'Serveur OpenCode démarré et joint (boucle locale)' 'OK' "$ms ms" } else { Ligne 'Serveur OpenCode démarré et joint (boucle locale)' 'ÉCHEC' (Raison $code $sortie) }
        } else {
            Ligne 'Autorisation sur le dossier d''OpenCode' 'ÉCHEC' "$installation : erreur Windows $erreur"
        }
    } else {
        Ligne 'OpenCode démarre' 'NON ESSAYÉ' 'opencode introuvable dans le PATH'
    }
} catch {
    Ligne 'Essai interrompu' 'ÉCHEC' $_.Exception.Message
} finally {
    foreach ($nom in $avant.Keys) { [Environment]::SetEnvironmentVariable($nom, $avant[$nom]) }
    if ($jeton -ne [IntPtr]::Zero) { [AlfredAgent]::Close($jeton) }
    $reste = @()
    if ($bureau -and [AlfredAgent]::Desktop($sid, $false)) { $reste += 'bureau' }
    foreach ($parent in $dessus.Keys) {
        try { [AlfredAgent]::SetDacl($parent, $dessus[$parent]) } catch { $reste += $parent }
    }
    if ($installation) { [AlfredAgent]::Access($installation, $sid, 0, $false) | Out-Null }
    if (Test-Path $racine) { Remove-Item -Recurse -Force $racine -ErrorAction SilentlyContinue }
    if (Test-Path $racine) { $reste += $racine }
    foreach ($chemin in @($dessus.Keys) + @($installation)) {
        if ($chemin -and (Test-Path $chemin) -and ((& icacls $chemin 2>&1 | Out-String) -match [regex]::Escape($sid))) { $reste += $chemin }
    }
    if (-not $reste) { Ligne 'Nettoyage (autorisations, dossiers)' 'OK' } else { Ligne 'Nettoyage (autorisations, dossiers)' 'ÉCHEC' ($reste -join ', ') }
}

$texte = ($lignes | Format-Table -AutoSize -Wrap | Out-String -Width 200)
$entete = "Essai du bac à sable d'Alfred - Windows {0} - PowerShell {1} - {2}" -f [Environment]::OSVersion.Version, $PSVersionTable.PSVersion, (Get-Date -Format 'yyyy-MM-dd HH:mm')
Set-Content -Path $rapport -Value ($entete + "`r`n" + $texte) -Encoding UTF8
Write-Host ''
Write-Host $texte
Write-Host "Tableau enregistré dans : $rapport" -ForegroundColor Cyan
Write-Host 'Renvoyez ce tableau (ou ce fichier) tel quel.'

if ($CI) {
    $echecs = @($lignes | Where-Object { $_.'Résultat' -eq 'ÉCHEC' -and $_.'Étape' -notlike 'Lancé sans droits*' })
    if ($echecs.Count -gt 0) { exit 1 }
}
