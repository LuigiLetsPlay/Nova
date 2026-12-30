# Zweite Prüfstufe für „Fähigkeiten ohne Rückfrage“ (siehe skills.rs, `parser_erlaubt`).
#
# PowerShell selbst zerlegt das Skript aus $NovaArgs.code, OHNE es auszuführen. Jeder Baustein muss ausdrücklich
# erlaubt sein – alles Unbekannte heißt NEIN. So kann kein Trick mit Anführungszeichen, Kommentaren oder Kurznamen
# etwas verstecken: Geprüft wird genau das, was PowerShell später wirklich ausführen würde.
#
# Erlaubt sind: die lesenden Befehle aus $NovaArgs.erlaubt, Variablen, Eigenschaften lesen, Rechnen und Vergleichen,
# if/foreach/while/switch/try, Zuweisungen an einfache Variablen, Umwandlungen in die Typen aus $NovaArgs.typen,
# die reinen Text- und Datumsmethoden aus $NovaArgs.methoden und die Rechenhelfer aus $NovaArgs.statisch.
# Nicht erlaubt sind u. a.: alle anderen Methodenaufrufe, & und . als Aufruf, Umleitungen in Dateien, Funktionen,
# andere Rechner (-ComputerName, \\rechner\…), $env:… oder $alias:… setzen, ForEach-Object mit einem Methodennamen.
#
# Läuft auch im eingeschränkten Sprachmodus (Constrained Language, z. B. mit Smart App Control): Dort sind
# .NET-Aufrufe gesperrt. Darum kommt hier außer dem ersten Zerlege-Versuch kein Methodenaufruf auf fremden Objekten
# vor – der Baum wird nur über Eigenschaften abgelaufen.
#
# Antwort: genau „JA“ oder „NEIN: <Baustein> bei: <Stelle>“. Jeder Fehler hier zählt als NEIN.
$code = [string]$NovaArgs.code

function Liste($werte) {
    $h = @{}
    foreach ($w in $werte) { $h[([string]$w).ToLower()] = $true }
    return $h
}
$erlaubt = Liste $NovaArgs.erlaubt
$typen = Liste $NovaArgs.typen
$methoden = Liste $NovaArgs.methoden
$statisch = Liste $NovaArgs.statisch
$cim = Liste $NovaArgs.cim
$raeume = Liste $NovaArgs.raeume
$quellen = Liste $NovaArgs.quellen
if ($erlaubt.Count -eq 0) { return 'NEIN: keine Liste' }

# Diese Wörter können schon beim Zerlegen etwas nachladen (using module, DSC) – darum vorher aussortieren
if ($code -match '(?i)\b(using|configuration)\b') { return 'NEIN: using/configuration' }
# Rechnernamen nehmen manche Befehle auch aus der Pipeline an ([pscustomobject]@{ComputerName=…} | Get-Service)
# Nur den eigenen Namen nachzulesen ($env:COMPUTERNAME) ist erlaubt
if (($code -replace '(?i)\$env:computername(?!\w)', ' ') -match '(?i)computername|cimsession') { return 'NEIN: anderer Rechner' }

# 1. Versuch: der Parser direkt. Im eingeschränkten Sprachmodus ist dieser Aufruf gesperrt und wirft einen Fehler.
$ast = $null
try {
    $tok = $null
    $err = $null
    $ast = [System.Management.Automation.Language.Parser]::ParseInput($code, [ref]$tok, [ref]$err)
    if ($err -and $err.Count -gt 0) { return 'NEIN: Syntaxfehler' }
}
catch { $ast = $null }
# 2. Versuch: Eine Funktion aus dem Text anlegen. Auch das zerlegt ihn nur – die Funktion wird nie aufgerufen.
if ($null -eq $ast) {
    try {
        Set-Item -LiteralPath 'function:\NovaPruefling__' -Value $code -ErrorAction Stop
        $ast = (Get-Item -LiteralPath 'function:\NovaPruefling__' -ErrorAction Stop).ScriptBlock.Ast
    }
    catch { return 'NEIN: nicht lesbar' }
}
if ($null -eq $ast) { return 'NEIN: nicht lesbar' }

$immer = Liste @('NamedBlockAst', 'ParamBlockAst', 'NamedAttributeArgumentAst', 'StatementBlockAst', 'ConstantExpressionAst',
    'IndexExpressionAst', 'ConvertExpressionAst', 'ParenExpressionAst', 'SubExpressionAst',
    'ArrayExpressionAst', 'ArrayLiteralAst', 'HashtableAst', 'ScriptBlockExpressionAst', 'IfStatementAst',
    'ForStatementAst', 'WhileStatementAst', 'DoWhileStatementAst', 'DoUntilStatementAst', 'SwitchStatementAst',
    'ReturnStatementAst', 'BreakStatementAst', 'ContinueStatementAst', 'ThrowStatementAst', 'TryStatementAst',
    'CatchClauseAst')
$schleife = Liste @('foreach-object', 'foreach', '%')
# Einträge mit * am Ende gelten für alles, was so anfängt (Win32_PerfFormattedData_…)
$cimAnfang = @()
foreach ($k in $cim.Keys) { if ($k.EndsWith('*')) { $cimAnfang += $k.Substring(0, $k.Length - 1) } }

# Name des Bausteins, z. B. „CommandAst“ – ohne GetType(), das im eingeschränkten Modus gesperrt ist
function Typ($n) {
    if ($null -eq $n) { return '' }
    return ([string]$n.PSObject.TypeNames[0]) -replace '^.*\.', ''
}
function IstAst($v) {
    if ($null -eq $v) { return $false }
    return (@($v.PSObject.TypeNames) -contains 'System.Management.Automation.Language.Ast')
}
function Anzahl($c) {
    $i = 0
    foreach ($x in $c) { $i++ }
    return $i
}
# Alle Bausteine direkt unterhalb von $n: jede Eigenschaft, auch Listen und Paare (if, switch, @{}). Ausgelassen
# werden nur „Parent“ (der Weg zurück) und „StaticType“ (kein Baustein; das Lesen würde den Typ nachschlagen).
function Kinder($n) {
    foreach ($p in $n.PSObject.Properties) {
        if ($p.Name -eq 'Parent' -or $p.Name -eq 'StaticType') { continue }
        foreach ($v in $p.Value) {
            if ($null -eq $v) { continue }
            if (IstAst $v) { $v }
            elseif (([string]$v.PSObject.TypeNames[0]) -like 'System.Tuple*') {
                if (IstAst $v.Item1) { $v.Item1 }
                if (IstAst $v.Item2) { $v.Item2 }
            }
        }
    }
}

function Lesbar($v) {
    if ($v.Splatted) { return $false }
    $p = $v.VariablePath
    if ($p.IsDriveQualified -and ([string]$p.DriveName) -ne 'env') { return $false }
    $name = (([string]$p.UserPath) -replace '^[^:]*:', '').ToLower()
    return ($name -ne 'psdefaultparametervalues')
}
function Schreibbar($v) {
    if ((Typ $v) -ne 'VariableExpressionAst') { return $false }
    if (-not (Lesbar $v)) { return $false }
    $p = $v.VariablePath
    if (-not $p.IsUnqualified) { return $false }
    $name = ([string]$p.UserPath).ToLower()
    return ($name -notmatch '^ps') -and (@('ofs', 'host', 'executioncontext') -notcontains $name)
}
function TypOk($name) {
    $kurz = (([string]$name).ToLower() -replace '^system\.', '') -replace '\[\]$', ''
    return $typen.ContainsKey($kurz)
}
# Ein Typ als Wert darf nur an zwei Stellen stehen: als Ziel eines erlaubten :: -Zugriffs ([math]::Round(…)) und
# rechts von -is, -isnot, -as mit einem der harmlosen Typen. Sonst könnte er als Wert weitergereicht werden.
function StatischOk($n) {
    $p = $n.Parent
    $pt = Typ $p
    if ($pt -eq 'BinaryExpressionAst') {
        $r = $p.Right.Extent
        $b = $n.Extent
        return (@('Is', 'IsNot', 'As') -contains "$($p.Operator)") -and ($r.StartOffset -eq $b.StartOffset) -and
            ($r.EndOffset -eq $b.EndOffset) -and (TypOk $n.TypeName.FullName)
    }
    if (($pt -ne 'MemberExpressionAst') -and ($pt -ne 'InvokeMemberExpressionAst')) { return $false }
    if ((-not $p.Static) -or ((Typ $p.Member) -ne 'StringConstantExpressionAst')) { return $false }
    $a = $p.Expression.Extent
    $b = $n.Extent
    if (($a.StartOffset -ne $b.StartOffset) -or ($a.EndOffset -ne $b.EndOffset)) { return $false }
    $typ = ([string]$n.TypeName.FullName).ToLower() -replace '^system\.', ''
    $glied = ([string]$p.Member.Value).ToLower()
    return $statisch.ContainsKey($typ + '::' + $glied) -or $statisch.ContainsKey($typ + '::*')
}

function Passt($p, $voll, $min) { return ($p.Length -ge $min) -and $voll.StartsWith($p) }
function KlasseOk($w) {
    if ($cim.ContainsKey($w)) { return $true }
    foreach ($a in $cimAnfang) { if ($w.StartsWith($a) -and $w.Length -gt $a.Length) { return $true } }
    return $false
}
# Get-CimInstance nur mit einer Klasse, deren Abfrage nichts auslöst (Win32_Product würde Installationen
# reparieren, Win32_PingStatus ins Netz gehen)
function CimOk($e) {
    $vorher = ''
    $klasse = $false
    for ($i = 1; $i -lt $e.Count; $i++) {
        $x = $e[$i]
        if ((Typ $x) -eq 'CommandParameterAst') {
            if ($x.Argument) { return $false }
            $vorher = ([string]$x.ParameterName).ToLower()
            if ((Passt $vorher 'keyonly' 1) -or (Passt $vorher 'shallow' 1) -or (Passt $vorher 'verbose' 1) -or (Passt $vorher 'debug' 1)) { $vorher = '' }
            continue
        }
        $wert = $null
        if ((Typ $x) -eq 'StringConstantExpressionAst') { $wert = ([string]$x.Value).ToLower() }
        if ($vorher -eq '' -or (Passt $vorher 'classname' 2)) {
            if ($null -eq $wert -or -not (KlasseOk $wert)) { return $false }
            $klasse = $true
        }
        elseif (Passt $vorher 'namespace' 1) {
            if ($null -eq $wert -or -not $raeume.ContainsKey(($wert -replace '\\', '/'))) { return $false }
        }
        elseif (-not ((Passt $vorher 'filter' 1) -or (Passt $vorher 'property' 1) -or (Passt $vorher 'operationtimeoutsec' 1) -or
                (Passt $vorher 'erroraction' 6) -or $vorher -eq 'ea' -or (Passt $vorher 'warningaction' 8) -or $vorher -eq 'wa')) { return $false }
        $vorher = ''
    }
    return $klasse
}

# Prüft einen einzelnen Baustein. $true = erlaubt.
function Baustein($n) {
    $t = Typ $n
    if ($immer.ContainsKey($t)) { return $true }
    if ($t -eq 'ScriptBlockAst') {
        return (-not $n.ScriptRequirements) -and (-not $n.DynamicParamBlock) -and ((Anzahl $n.UsingStatements) -eq 0)
    }
    if ($t -eq 'ParameterAst') { return (Schreibbar $n.Name) }
    if ($t -eq 'AttributeAst') { return (@('parameter', 'cmdletbinding') -contains ([string]$n.TypeName.FullName).ToLower()) }
    if ($t -eq 'TypeConstraintAst') {
        $name = ([string]$n.TypeName.FullName).ToLower()
        if ((Typ $n.Parent) -eq 'CatchClauseAst') { return ($name -match '^[a-z0-9_.]+exception$') }
        return (TypOk $name)
    }
    if ($t -eq 'PipelineAst') {
        if ($n.Background) { return $false }
        # Diese Befehle nehmen (in manchen Versionen) einen Rechnernamen, eine Sitzung oder einen Namensraum auch aus
        # der Pipeline an – darum nur am Anfang erlaubt
        $i = 0
        foreach ($el in $n.PipelineElements) {
            if ($i -gt 0 -and (Typ $el) -eq 'CommandAst') {
                $erstes = @($el.CommandElements)[0]
                if ((Typ $erstes) -eq 'StringConstantExpressionAst' -and $quellen.ContainsKey(([string]$erstes.Value).ToLower())) { return $false }
            }
            $i++
        }
        return $true
    }
    if ($t -eq 'CommandExpressionAst') { return ((Anzahl $n.Redirections) -eq 0) }
    if ($t -eq 'CommandAst') {
        $e = @($n.CommandElements)
        $k = $e[0]
        if (("$($n.InvocationOperator)" -ne 'Unknown') -or ((Anzahl $n.Redirections) -ne 0) -or $n.DefiningKeyword) { return $false }
        if (((Typ $k) -ne 'StringConstantExpressionAst') -or ("$($k.StringConstantType)" -ne 'BareWord')) { return $false }
        $name = ([string]$k.Value).ToLower()
        if ($schleife.ContainsKey($name)) {
            # ForEach-Object nur mit Skriptblöcken: „foreach Delete“ würde eine Methode aufrufen
            for ($i = 1; $i -lt $e.Count; $i++) {
                $x = $e[$i]
                $xt = Typ $x
                if ($xt -eq 'ScriptBlockExpressionAst') { continue }
                if ($xt -eq 'CommandParameterAst' -and (-not $x.Argument) -and (@('begin', 'process', 'end') -contains ([string]$x.ParameterName).ToLower())) { continue }
                return $false
            }
            return $true
        }
        if (-not $erlaubt.ContainsKey($name)) { return $false }
        if ($name -eq 'get-ciminstance') { return (CimOk $e) }
        if ($name -eq 'get-hotfix') {
            # Sein -ComputerName hört auch auf -IPAddress und -__Server; -Credential gibt es dort ebenfalls
            foreach ($x in $e) {
                if ((Typ $x) -eq 'CommandParameterAst') {
                    $p = ([string]$x.ParameterName).ToLower()
                    if (-not (($p -eq 'id') -or ($p -eq 'hfid') -or (Passt $p 'description' 1) -or (Passt $p 'erroraction' 6) -or ($p -eq 'ea'))) { return $false }
                }
            }
        }
        if ($quellen.ContainsKey($name)) {
            # -InputObject @{ MachineName = … } würde ein Objekt für einen anderen Rechner bauen
            foreach ($x in $e) {
                if ((Typ $x) -eq 'CommandParameterAst') {
                    $p = ([string]$x.ParameterName).ToLower()
                    if ($p.Length -ge 3 -and 'inputobject'.StartsWith($p)) { return $false }
                }
            }
        }
        # Kurznamen wie „sort“ oder „ls“ gelten nur, wenn sie hier wirklich Kurznamen sind – sonst wäre es ein Programm
        if ($name -notmatch '-') { return (Test-Path -LiteralPath ('alias:\' + $name)) }
        return $true
    }
    if ($t -eq 'CommandParameterAst') {
        $p = ([string]$n.ParameterName).ToLower()
        # Kein anderer Rechner (-ComputerName, -CimSession, -Session) und keine Parameter, die Variablen beim Namen setzen
        return -not ('computername'.StartsWith($p) -or 'cimsession'.StartsWith($p) -or 'session'.StartsWith($p) -or
            'pipelinevariable'.StartsWith($p) -or ($p -match '^(cn|ov|ev|wv|iv|pv)$') -or
            ($p.Length -ge 4 -and 'outvariable'.StartsWith($p)) -or ($p.Length -ge 6 -and 'errorvariable'.StartsWith($p)) -or
            ($p.Length -ge 8 -and 'warningvariable'.StartsWith($p)) -or ($p.Length -ge 12 -and 'informationvariable'.StartsWith($p)))
    }
    # Netzwerkpfade: \\rechner\… und //rechner/…, auch hinter „FileSystem::“. Ein einzelnes '\\' (Trennzeichen) bleibt erlaubt.
    if ($t -eq 'StringConstantExpressionAst') { return (([string]$n.Value) -notmatch '^\s*(\\\\|//)\S|::\s*(\\\\|//)') }
    if ($t -eq 'ExpandableStringExpressionAst') { return (([string]$n.Value) -notmatch '\\\\|//') }
    if ($t -eq 'VariableExpressionAst') { return (Lesbar $n) }
    if ($t -eq 'TypeExpressionAst') { return (StatischOk $n) }
    if ($t -eq 'MemberExpressionAst') {
        return ((Typ $n.Member) -eq 'StringConstantExpressionAst') -and ((-not $n.Static) -or ((Typ $n.Expression) -eq 'TypeExpressionAst'))
    }
    if ($t -eq 'InvokeMemberExpressionAst') {
        if ((Typ $n.Member) -ne 'StringConstantExpressionAst') { return $false }
        if ($n.Static) { return ((Typ $n.Expression) -eq 'TypeExpressionAst') }
        return $methoden.ContainsKey(([string]$n.Member.Value).ToLower())
    }
    if ($t -eq 'BinaryExpressionAst') {
        # -as wandelt um wie [typ]wert – auch wenn der Typ nur als Text dasteht: 'datei' -as 'IO.StreamWriter' leert
        # die Datei. Darum muss rechts ein Typ in eckigen Klammern stehen (welcher, prüft StatischOk).
        if (@('Is', 'IsNot', 'As') -contains "$($n.Operator)") { return ((Typ $n.Right) -eq 'TypeExpressionAst') }
        return $true
    }
    if ($t -eq 'UnaryExpressionAst') {
        if ("$($n.TokenKind)" -match 'PlusPlus|MinusMinus') { return (Schreibbar $n.Child) }
        return $true
    }
    if ($t -eq 'ForEachStatementAst') { return (Schreibbar $n.Variable) -and ("$($n.Flags)" -eq 'None') }
    if ($t -eq 'AssignmentStatementAst') {
        $l = $n.Left
        if ((Typ $l) -eq 'ConvertExpressionAst') { $l = $l.Child }
        return (Schreibbar $l)
    }
    return $false
}

# Läuft den ganzen Baum ab. '' = alles erlaubt, sonst der Grund.
function Pruefe($n) {
    if (-not (Baustein $n)) {
        $wo = [string]$n.Extent.Text
        if ($wo.Length -gt 60) { $wo = $wo.Substring(0, 60) }
        return 'NEIN: ' + (Typ $n) + ' bei: ' + $wo
    }
    foreach ($k in (Kinder $n)) {
        $g = Pruefe $k
        if ($g) { return $g }
    }
    return ''
}

$grund = Pruefe $ast
if ($grund) { return $grund }
'JA'
