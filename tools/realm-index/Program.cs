using System.Text.Json;
using System.Text.Json.Serialization;
using Realms;

static string NormPath(string? p) =>
    string.IsNullOrEmpty(p) ? "" : p.Replace('\\', '/').TrimStart('/');

static bool IsAudioSample(string path) =>
    path.EndsWith(".wav", StringComparison.OrdinalIgnoreCase)
    || path.EndsWith(".ogg", StringComparison.OrdinalIgnoreCase)
    || path.EndsWith(".mp3", StringComparison.OrdinalIgnoreCase)
    || path.EndsWith(".flac", StringComparison.OrdinalIgnoreCase);

var sourcePath = args.Length > 0 && !args[0].StartsWith("--")
    ? args[0]
    : Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),
        ".local", "share", "osu", "client.realm");

if (!File.Exists(sourcePath))
{
    Console.Error.WriteLine($"realm-index: file not found: {sourcePath}");
    return 1;
}

var tempPath = Path.Combine(Path.GetTempPath(), $"clip-thing-idk-realm-{Guid.NewGuid():N}.realm");
try
{
    File.Copy(sourcePath, tempPath, overwrite: true);

    var config = new RealmConfiguration(tempPath)
    {
        IsReadOnly = true,
        IsDynamic = true,
    };

    using var realm = Realm.GetInstance(config);

    if (args.Contains("--inspect"))
    {
        foreach (var objSchema in realm.Schema)
        {
            Console.Error.WriteLine($"Schema: {objSchema.Name}");
            foreach (var p in objSchema)
                Console.Error.WriteLine($"  {p.Name}: {p.Type} ({p.ObjectType})");
        }
        return 0;
    }

    var beatmaps = new List<BeatmapEntry>();
    var setSamples = new List<List<string[]>>();
    var hashToMd5 = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);

    foreach (var set in realm.DynamicApi.All("BeatmapSet"))
    {
        var setApi = set.DynamicApi;
        if (setApi.Get<bool>("DeletePending"))
            continue;

        var setBeatmaps = setApi.GetList<IRealmObjectBase>("Beatmaps");
        if (setBeatmaps.Count == 0)
            continue;

        // Index all files of the BeatmapSet once.
        var byName = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        var audioFiles = new List<(string Norm, string Hash)>();

        foreach (var usage in setApi.GetList<IRealmObjectBase>("Files"))
        {
            var fname = usage.DynamicApi.Get<string>("Filename") ?? "";
            var fileObj = usage.DynamicApi.Get<IRealmObjectBase?>("File");
            var fhash = fileObj?.DynamicApi.Get<string>("Hash") ?? "";
            if (string.IsNullOrEmpty(fhash))
                continue;

            var norm = NormPath(fname);
            byName[norm] = fhash;

            if (IsAudioSample(norm))
                audioFiles.Add((norm, fhash));
        }

        // Track main track audio filenames used by diffs in this set so we can exclude them from hitsound samples.
        var mainAudioNames = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var b in setBeatmaps)
        {
            var meta = b.DynamicApi.Get<IRealmObjectBase?>("Metadata");
            var audioName = NormPath(meta?.DynamicApi.Get<string>("AudioFile"));
            if (!string.IsNullOrEmpty(audioName))
                mainAudioNames.Add(audioName);
        }

        int? samplesIdx = null;
        if (audioFiles.Count > 0)
        {
            var samples = new List<string[]>();
            foreach (var (norm, fhash) in audioFiles)
            {
                if (!mainAudioNames.Contains(norm))
                    samples.Add(new[] { norm, fhash });
            }
            if (samples.Count > 0)
            {
                samplesIdx = setSamples.Count;
                setSamples.Add(samples);
            }
        }

        foreach (var b in setBeatmaps)
        {
            var api = b.DynamicApi;
            var md5 = api.Get<string>("MD5Hash") ?? "";
            var hash = api.Get<string>("Hash") ?? "";
            if (string.IsNullOrEmpty(md5))
                continue;

            if (!string.IsNullOrEmpty(hash))
                hashToMd5[hash] = md5;

            if (string.IsNullOrEmpty(hash))
                continue;

            var meta = api.Get<IRealmObjectBase?>("Metadata");
            var artist = meta?.DynamicApi.Get<string>("Artist") ?? "";
            var title = meta?.DynamicApi.Get<string>("Title") ?? "";
            var version = api.Get<string>("DifficultyName") ?? "";
            var author = meta?.DynamicApi.Get<IRealmObjectBase?>("Author");
            var creator = author?.DynamicApi.Get<string>("Username") ?? "";

            var audioName = NormPath(meta?.DynamicApi.Get<string>("AudioFile"));
            var bgName = NormPath(meta?.DynamicApi.Get<string>("BackgroundFile"));

            string? audioHash = !string.IsNullOrEmpty(audioName) && byName.TryGetValue(audioName, out var ah) ? ah : null;
            string? bgHash = !string.IsNullOrEmpty(bgName) && byName.TryGetValue(bgName, out var bh) ? bh : null;

            var ruleset = api.Get<IRealmObjectBase?>("Ruleset");
            int rulesetId = ruleset != null ? ruleset.DynamicApi.Get<int>("OnlineID") : 0;

            beatmaps.Add(new BeatmapEntry(
                md5,
                hash,
                audioHash,
                bgHash,
                samplesIdx,
                artist,
                title,
                version,
                creator,
                rulesetId
            ));
        }
    }

    var scores = new List<ScoreEntry>();
    foreach (var s in realm.DynamicApi.All("Score"))
    {
        var api = s.DynamicApi;
        if (api.Get<bool>("DeletePending"))
            continue;

        var bInfo = api.Get<IRealmObjectBase?>("BeatmapInfo");
        var beatmapMd5 = bInfo?.DynamicApi.Get<string>("MD5Hash") ?? "";
        if (string.IsNullOrEmpty(beatmapMd5))
        {
            var bHash = api.Get<string>("BeatmapHash") ?? "";
            if (!string.IsNullOrEmpty(bHash) && hashToMd5.TryGetValue(bHash, out var mappedMd5))
                beatmapMd5 = mappedMd5;
        }

        var user = api.Get<IRealmObjectBase?>("User");
        var username = user?.DynamicApi.Get<string>("Username") ?? "";

        var modsJson = api.Get<string>("Mods") ?? "";
        var statsJson = api.Get<string>("Statistics") ?? "";
        var totalScore = api.Get<long>("TotalScore");
        var accuracy = api.Get<double>("Accuracy");
        var maxCombo = api.Get<int>("MaxCombo");
        var date = api.Get<DateTimeOffset>("Date");

        var ruleset = api.Get<IRealmObjectBase?>("Ruleset");
        int rulesetId = ruleset != null ? ruleset.DynamicApi.Get<int>("OnlineID") : 0;

        string? replayHash = null;
        var sFiles = api.GetList<IRealmObjectBase>("Files");
        foreach (var usage in sFiles)
        {
            var fname = usage.DynamicApi.Get<string>("Filename") ?? "";
            var fileObj = usage.DynamicApi.Get<IRealmObjectBase?>("File");
            var fhash = fileObj?.DynamicApi.Get<string>("Hash") ?? "";
            if (string.IsNullOrEmpty(fhash))
                continue;

            if (fname.EndsWith(".osr", StringComparison.OrdinalIgnoreCase) || replayHash == null)
                replayHash = fhash;
        }

        scores.Add(new ScoreEntry(
            beatmapMd5,
            username,
            modsJson,
            statsJson,
            totalScore,
            accuracy,
            maxCombo,
            date.ToUnixTimeSeconds(),
            replayHash,
            rulesetId
        ));
    }

    var output = new IndexOutput(beatmaps, setSamples, scores);
    var jsonOpts = new JsonSerializerOptions
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
    };

    using var stdout = Console.OpenStandardOutput();
    JsonSerializer.Serialize(stdout, output, jsonOpts);
    return 0;
}
catch (Exception ex)
{
    Console.Error.WriteLine($"realm-index error: {ex}");
    return 1;
}
finally
{
    TryDeleteFile(tempPath);
    TryDeleteFile(tempPath + ".lock");
    TryDeleteFile(tempPath + ".note");
    TryDeleteDir(tempPath + ".management");
}

static void TryDeleteFile(string path)
{
    try { if (File.Exists(path)) File.Delete(path); } catch { }
}

static void TryDeleteDir(string path)
{
    try { if (Directory.Exists(path)) Directory.Delete(path, recursive: true); } catch { }
}

record IndexOutput(List<BeatmapEntry> Beatmaps, List<List<string[]>> SetSamples, List<ScoreEntry> Scores);

record BeatmapEntry(
    string Md5,
    string Osu,
    string? Audio,
    string? Bg,
    int? Set,
    string Artist,
    string Title,
    string Version,
    string Creator,
    int Ruleset
);

record ScoreEntry(
    string BeatmapMd5,
    string User,
    string Mods,
    string Statistics,
    long TotalScore,
    double Accuracy,
    int MaxCombo,
    long Date,
    string? ReplayHash,
    int Ruleset
);
