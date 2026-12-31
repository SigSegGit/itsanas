package fr.ngas.itsanas

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.AddPhotoAlternate
import androidx.compose.material.icons.filled.BrokenImage
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.CloudQueue
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.Image
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.PersonAdd
import androidx.compose.material.icons.filled.PhonelinkErase
import androidx.compose.material.icons.filled.PhotoLibrary
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.RemoveCircleOutline
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Share
import androidx.compose.material.icons.filled.Star
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Snackbar
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What the menu of the photos opens. */
private enum class Tool { OFFLOAD, ALIKE }

/** What goes to another account: the album looked at, or the photos chosen. */
private enum class Giving { ALBUM, PHOTOS }

/** The two ways to look at the account. */
enum class HomeView {
    PHOTOS, FILES;

    companion object {
        private const val PREFS = "itsanas.ui"
        private const val KEPT = "view"

        /** The one on the screen, until the application ends: Settings comes back to it. */
        var now by mutableStateOf<HomeView?>(null)

        private fun preferences(context: android.content.Context) =
            context.getSharedPreferences(PREFS, android.content.Context.MODE_PRIVATE)

        /** The one the person last chose; null while they never did. */
        fun chosen(context: android.content.Context): HomeView? =
            preferences(context).getString(KEPT, null)?.let { word -> entries.firstOrNull { it.name == word } }

        fun choose(context: android.content.Context, view: HomeView) {
            now = view
            preferences(context).edit().putString(KEPT, view.name).apply()
        }

        /** The account left this phone. */
        fun forget(context: android.content.Context) {
            now = null
            Shortcuts.forget(context)
            preferences(context).edit().remove(KEPT).commit()
        }
    }
}

/**
 * The open account: its photos or its files. The photos first for who has some and never
 * said otherwise; the files when another application shares some in, which they take.
 */
@Composable
internal fun Home(shared: List<android.net.Uri>, onTaken: () -> Unit, onSettings: (section: String) -> Unit, complain: (String) -> Unit) {
    val context = LocalContext.current
    LaunchedEffect(Unit) { Shortcuts.offer(context) }
    LaunchedEffect(Shortcuts.asked) {
        when (Shortcuts.asked) {
            Shortcuts.Ask.PHOTOS -> {
                Shortcuts.done()
                HomeView.now = HomeView.PHOTOS
            }
            null -> Unit
            // The files do the rest.
            else -> HomeView.now = HomeView.FILES
        }
    }
    var library by remember { mutableStateOf<Library?>(null) }
    val grid = rememberSaveable(saver = LazyGridState.Saver) { LazyGridState() }

    LaunchedEffect(Unit) {
        if (shared.isNotEmpty()) HomeView.now = HomeView.FILES
        if (HomeView.now != null) return@LaunchedEffect
        HomeView.now = HomeView.chosen(context) ?: try {
            library = Photos.library()
            if (library?.photos.isNullOrEmpty()) HomeView.FILES else HomeView.PHOTOS
        } catch (left: CancellationException) {
            throw left
        } catch (error: Exception) {
            // The files say what is wrong with the account.
            HomeView.FILES
        }
    }
    val bar: @Composable () -> Unit = {
        NavigationBar {
            Tab(HomeView.PHOTOS, Icons.Default.Image, R.string.photos_title, "view-photos")
            Tab(HomeView.FILES, Icons.Default.Folder, R.string.files_title, "view-files")
        }
    }
    when (HomeView.now) {
        null -> Centred { CircularProgressIndicator() }
        HomeView.FILES -> Files(shared, onTaken, onSettings, bar, complain)
        HomeView.PHOTOS -> PhotosScreen(library, { library = it }, grid, { onSettings("") }, bar, complain)
    }
}

@Composable
private fun androidx.compose.foundation.layout.RowScope.Tab(view: HomeView, icon: ImageVector, name: Int, tag: String) {
    val context = LocalContext.current
    NavigationBarItem(
        selected = HomeView.now == view,
        onClick = { HomeView.choose(context, view) },
        icon = { Icon(icon, null) },
        label = { Text(stringResource(name)) },
        modifier = Modifier.testTag(tag),
    )
}

@Composable
internal fun PhotosScreen(
    library: Library?,
    onLibrary: (Library) -> Unit,
    grid: LazyGridState,
    onSettings: () -> Unit,
    bottomBar: @Composable () -> Unit,
    complain: (String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    // The path of the photo on the whole screen.
    var opened by rememberSaveable { mutableStateOf<String?>(null) }

    // What the menu opened over the photos.
    var tool by rememberSaveable { mutableStateOf<Tool?>(null) }
    // The album or the days looked at, by its id; null for every photo.
    var within by rememberSaveable { mutableStateOf<String?>(null) }
    val picked = remember { mutableStateListOf<String>() }
    var adding by remember { mutableStateOf(false) }
    var doomed by remember { mutableStateOf(emptyList<Photo>()) }
    // What the name of another account is asked for.
    var giving by remember { mutableStateOf<Giving?>(null) }
    val snackbar = remember { SnackbarHostState() }

    val shelf = library?.shelf?.firstOrNull { it.id == within }
    val shown = remember(library, within) { if (library != null && shelf != null) library.of(shelf) else library }

    suspend fun load() = try {
        onLibrary(Photos.library())
    } catch (left: CancellationException) {
        throw left
    } catch (error: Exception) {
        complain(error.message ?: "could not read the account")
    }

    fun act(what: suspend () -> Unit) {
        scope.launch {
            busy = true
            try {
                what()
                load()
            } catch (left: CancellationException) {
                throw left
            } catch (error: Exception) {
                complain(error.message ?: "could not do it")
            } finally {
                busy = false
            }
        }
    }

    /** To the photos chosen, which are then chosen no more. */
    fun withPicked(what: suspend (List<String>) -> Unit) {
        val paths = picked.toList()
        picked.clear()
        act { what(paths) }
    }

    val importing by PhoneFolder.importing.collectAsState()
    // Read again on the way in, and when the phone's own folders were copied.
    LaunchedEffect(importing.running) { load() }
    BackHandler(within != null) { within = null }
    BackHandler(picked.isNotEmpty()) { picked.clear() }

    Box(Modifier.fillMaxSize()) {
        Scaffold(
            snackbarHost = { SnackbarHost(snackbar) { Snackbar(it, Modifier.testTag("photos-told")) } },
            bottomBar = { if (shelf == null && picked.isEmpty()) bottomBar() },
            topBar = {
                when {
                    picked.isNotEmpty() -> PickedBar(
                        picked.size,
                        shelf,
                        onClose = { picked.clear() },
                        onStar = { withPicked { Albums.add(Albums.FAVOURITES, it) } },
                        onAlbum = { adding = true },
                        onShare = {
                            val photos = library?.photos.orEmpty().filter { it.path in picked }
                            withPicked { sendAll(context, photos.map { Account.openable(context, it.known) }) }
                        },
                        onSend = { giving = Giving.PHOTOS },
                        onTakeOut = { withPicked { paths -> Albums.remove(shelf!!.id, paths) } },
                        onDelete = {
                            scope.launch {
                                runCatching { Trash.readRules() }
                                doomed = library?.photos.orEmpty().filter { it.path in picked }
                            }
                        },
                    )
                    shelf != null -> ShelfBar(
                        shelf,
                        onBack = { within = null },
                        onRename = { name -> act { Albums.rename(shelf.id, name) } },
                        onDelete = {
                            within = null
                            act { Albums.delete(shelf.id) }
                        },
                        onShare = { giving = Giving.ALBUM },
                        onStop = { act { shelf.with.forEach { Members.stop(it.id) } } },
                    )
                    else -> PhotosBar(
                        library,
                        onSync = { act { round(context) } },
                        onSettings = onSettings,
                        onTool = { tool = it },
                    )
                }
            },
        ) { padding ->
            Column(Modifier.padding(padding).fillMaxSize()) {
                if (busy) LinearProgressIndicator(Modifier.fillMaxWidth().padding(8.dp))
                if (shelf == null) {
                    Offers(library, { scope.launch { snackbar.showSnackbar(it) } }, complain) {
                        round(context)
                        load()
                    }
                } else if (shelf.with.isNotEmpty()) {
                    Text(
                        withWhom(shelf),
                        Modifier.padding(horizontal = 16.dp, vertical = 4.dp).testTag("album-with"),
                        style = MaterialTheme.typography.labelMedium,
                    )
                }
                when {
                    shown == null -> Centred { CircularProgressIndicator() }
                    shown.photos.isEmpty() -> Centred {
                        Text(
                            stringResource(if (shelf == null) R.string.photos_empty else R.string.album_empty),
                            Modifier.padding(32.dp).testTag("photos-empty"),
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    }
                    else -> Grid(
                        shown,
                        if (shelf == null) grid else rememberLazyGridState(),
                        picked,
                        onShelf = { within = it.id },
                        onOpen = { opened = it.path },
                    )
                }
            }
        }
        val path = opened
        if (path != null && library != null && shown != null) {
            // Those on the screen when it opened, as they are now: a photo that is no favourite
            // any more stays under the finger that took its star away.
            val seen = remember { shown.photos.map { it.path } }
            PhotoView(
                photos = remember(library) {
                    val now = library.photos.associateBy { it.path }
                    seen.mapNotNull { now[it] }
                },
                first = remember { seen.indexOf(path).coerceAtLeast(0) },
                favourites = library?.favourites.orEmpty(),
                onChanged = { load() },
                onClose = { changed ->
                    opened = null
                    if (shelf == null) within = null
                    if (changed) scope.launch { load() }
                },
                complain = complain,
            )
        }
        val leave = {
            tool = null
            scope.launch { load() }
            Unit
        }
        when (tool) {
            Tool.OFFLOAD -> OffloadScreen(leave, complain)
            Tool.ALIKE -> AlikeScreen(leave, complain)
            null -> Unit
        }
    }

    if (adding) {
        AlbumDialog(
            library?.shelf.orEmpty().filter { it.album && it.add },
            onAlbum = { id ->
                adding = false
                withPicked { Albums.add(id, it) }
            },
            onNew = { name ->
                adding = false
                withPicked { Albums.create(name, it) }
            },
            onClose = { adding = false },
        )
    }
    giving?.let { what ->
        val ofAlbum = what == Giving.ALBUM
        GiveDialog(
            if (ofAlbum) stringResource(R.string.album_share_title, shelf?.name.orEmpty()) else stringResource(R.string.member_send),
            ofAlbum,
            onGive = { name, canAdd ->
                giving = null
                val offer: suspend (List<String>) -> Unit = { paths ->
                    if (ofAlbum) Members.album(shelf!!.id, name, canAdd) else Members.files(paths, name)
                    scope.launch { snackbar.showSnackbar(context.getString(R.string.give_offered, name)) }
                }
                if (ofAlbum) act { offer(emptyList()) } else withPicked(offer)
            },
            onClose = { giving = null },
        )
    }
    if (doomed.isNotEmpty()) {
        DeleteDialog(doomed.map { it.known }, { doomed = emptyList() }, doomed.any { it.also.isNotEmpty() }) {
            val paths = doomed.flatMap { it.paths }
            doomed = emptyList()
            withPicked {
                if ("waiting" in Trash.putMany(paths)) complain(context.getString(R.string.delete_waiting))
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PhotosBar(library: Library?, onSync: () -> Unit, onSettings: () -> Unit, onTool: (Tool) -> Unit) {
    var menu by remember { mutableStateOf(false) }
    TopAppBar(
        title = {
            Column {
                Text(stringResource(R.string.photos_title), maxLines = 1)
                library?.takeIf { it.photos.isNotEmpty() }?.let {
                    Text(
                        pluralStringResource(R.plurals.photos_count, it.photos.size, it.photos.size),
                        Modifier.testTag("photos-count"),
                        style = MaterialTheme.typography.labelSmall,
                    )
                }
            }
        },
        actions = {
            IconButton(onSync) { Icon(Icons.Default.Refresh, stringResource(R.string.files_sync)) }
            IconButton(onSettings, Modifier.testTag("photos-settings")) {
                Icon(Icons.Default.Settings, stringResource(R.string.files_settings))
            }
            IconButton({ menu = true }, Modifier.testTag("photos-menu")) {
                Icon(Icons.Default.MoreVert, stringResource(R.string.photos_sort))
                DropdownMenu(menu, { menu = false }) {
                    DropdownMenuItem(
                        { Text(stringResource(R.string.offload_title)) },
                        {
                            menu = false
                            onTool(Tool.OFFLOAD)
                        },
                        Modifier.testTag("photos-offload"),
                        { Icon(Icons.Default.PhonelinkErase, null) },
                    )
                    DropdownMenuItem(
                        { Text(stringResource(R.string.alike_title)) },
                        {
                            menu = false
                            onTool(Tool.ALIKE)
                        },
                        Modifier.testTag("photos-alike"),
                        { Icon(Icons.Default.PhotoLibrary, null) },
                    )
                }
            }
        },
    )
}

/** Over an album, the favourites or the days of another year. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ShelfBar(
    shelf: Shelf,
    onBack: () -> Unit,
    onRename: (String) -> Unit,
    onDelete: () -> Unit,
    onShare: () -> Unit,
    onStop: () -> Unit,
) {
    var menu by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf(false) }
    TopAppBar(
        title = { Text(shelfName(shelf), Modifier.testTag("shelf-name"), maxLines = 1, overflow = TextOverflow.Ellipsis) },
        navigationIcon = {
            IconButton(onBack, Modifier.testTag("shelf-back")) {
                Icon(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back))
            }
        },
        actions = {
            if (shelf.album) {
                IconButton({ menu = true }, Modifier.testTag("album-menu")) {
                    Icon(Icons.Default.MoreVert, stringResource(R.string.album_menu))
                    DropdownMenu(menu, { menu = false }) {
                        if (shelf.mine && shelf.photos.isNotEmpty()) {
                            DropdownMenuItem(
                                { Text(stringResource(R.string.album_share)) },
                                {
                                    menu = false
                                    onShare()
                                },
                                Modifier.testTag("album-share"),
                            )
                        }
                        if (shelf.with.isNotEmpty()) {
                            DropdownMenuItem(
                                { Text(stringResource(R.string.album_stop)) },
                                {
                                    menu = false
                                    onStop()
                                },
                                Modifier.testTag("album-stop"),
                            )
                        }
                        DropdownMenuItem(
                            { Text(stringResource(R.string.album_rename)) },
                            {
                                menu = false
                                renaming = true
                            },
                            Modifier.testTag("album-rename"),
                        )
                        DropdownMenuItem(
                            { Text(stringResource(R.string.album_delete)) },
                            {
                                menu = false
                                onDelete()
                            },
                            Modifier.testTag("album-delete"),
                        )
                    }
                }
            }
        },
    )
    if (renaming) {
        RenameAlbum(
            shelf,
            onName = {
                renaming = false
                onRename(it)
            },
            onClose = { renaming = false },
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PickedBar(
    count: Int,
    shelf: Shelf?,
    onClose: () -> Unit,
    onStar: () -> Unit,
    onAlbum: () -> Unit,
    onShare: () -> Unit,
    onSend: () -> Unit,
    onTakeOut: () -> Unit,
    onDelete: () -> Unit,
) {
    @Composable
    fun Do(icon: ImageVector, name: Int, tag: String, what: () -> Unit) =
        IconButton(what, Modifier.testTag(tag)) { Icon(icon, stringResource(name)) }
    TopAppBar(
        title = { Text("$count", Modifier.testTag("picked-count")) },
        navigationIcon = { Do(Icons.Default.Close, R.string.close, "picked-close", onClose) },
        actions = {
            if (shelf?.id != Albums.FAVOURITES) Do(Icons.Default.Star, R.string.photo_star, "picked-star", onStar)
            Do(Icons.Default.AddPhotoAlternate, R.string.album_add, "picked-album", onAlbum)
            if (shelf != null && shelf.years == 0 && shelf.add) {
                Do(Icons.Default.RemoveCircleOutline, R.string.album_take_out, "picked-out", onTakeOut)
            }
            Do(Icons.Default.Share, R.string.file_share, "picked-share", onShare)
            Do(Icons.Default.PersonAdd, R.string.member_send, "picked-send", onSend)
            Do(Icons.Default.Delete, R.string.file_delete, "picked-delete", onDelete)
        },
    )
}

/** A month and its photos, then the one before. Only what is on the screen is drawn. */
@Composable
private fun Grid(
    library: Library,
    state: LazyGridState,
    picked: MutableList<String>,
    onShelf: (Shelf) -> Unit,
    onOpen: (Photo) -> Unit,
) {
    val locale = LocalConfiguration.current.locales[0]
    LazyVerticalGrid(
        GridCells.Adaptive(88.dp),
        Modifier.fillMaxSize().testTag("photos-grid"),
        state,
        contentPadding = PaddingValues(horizontal = 2.dp),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        if (!library.complete) {
            item("unread", { GridItemSpan(maxLineSpan) }, "line") {
                Text(
                    stringResource(R.string.photos_unread),
                    Modifier.padding(horizontal = 14.dp, vertical = 8.dp),
                    style = MaterialTheme.typography.labelSmall,
                )
            }
        }
        if (library.shelf.isNotEmpty() && picked.isEmpty()) {
            item("shelves", { GridItemSpan(maxLineSpan) }, "shelves") { Shelves(library, onShelf) }
        }
        library.months.forEach { month ->
            item("month:${month.id}", { GridItemSpan(maxLineSpan) }, "month") {
                Text(
                    monthName(month.id, locale),
                    Modifier
                        .padding(start = 14.dp, end = 14.dp, top = 18.dp, bottom = 8.dp)
                        .testTag("photos-month")
                        .semantics { heading() },
                    style = MaterialTheme.typography.titleMedium,
                )
            }
            items(
                month.count,
                key = { library.photos[month.first + it].path },
                contentType = { "photo" },
            ) { index ->
                val photo = library.photos[month.first + index]
                val pick = { if (!picked.remove(photo.path)) picked.add(photo.path) }
                Cell(
                    photo,
                    locale,
                    if (picked.isEmpty()) null else photo.path in picked,
                    onOpen = { if (picked.isEmpty()) onOpen(photo) else pick() },
                    onPick = { pick() },
                )
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Cell(photo: Photo, locale: Locale, picked: Boolean?, onOpen: () -> Unit, onPick: () -> Unit) {
    val context = LocalContext.current
    var picture by remember(photo.key, photo.where) { mutableStateOf(Thumbs.ready(photo)) }
    var fails by remember(photo.key, photo.where) { mutableStateOf(Thumbs.fails(photo)) }
    LaunchedEffect(photo.key, photo.where) {
        if (picture == null) {
            // Where a phone runs this already. The clock of the scenarios does not: a picture
            // handed over from the thread that made it was lost there about once in fifteen screens.
            withContext(Dispatchers.Main.immediate) {
                picture = Thumbs.of(context, photo)
                fails = Thumbs.fails(photo)
            }
        }
    }
    val elsewhere = photo.where == Photo.Where.ELSEWHERE
    val said = buildString {
        append(photo.name)
        append(", ")
        append(takenOn(photo.taken, locale))
        if (elsewhere) append(", ").append(stringResource(R.string.file_not_here))
    }
    Box(
        Modifier
            .aspectRatio(1f)
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .combinedClickable(onLongClickLabel = stringResource(R.string.photo_pick), onLongClick = onPick, onClick = onOpen)
            .semantics {
                contentDescription = said
                if (picked != null) selected = picked
            }
            .testTag("photo-cell"),
        contentAlignment = Alignment.Center,
    ) {
        val quiet = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.6f)
        val drawn = picture
        when {
            drawn != null -> Image(
                remember(drawn) { drawn.asImageBitmap() },
                null,
                Modifier.fillMaxSize().testTag("photo-drawn"),
                contentScale = ContentScale.Crop,
            )
            elsewhere -> Icon(Icons.Default.CloudQueue, null, Modifier.size(24.dp).testTag("photo-elsewhere"), quiet)
            fails -> Icon(Icons.Default.BrokenImage, null, Modifier.size(24.dp).testTag("photo-undrawn"), quiet)
        }
        if (photo.film) {
            Badge(Icons.Default.PlayArrow, Modifier.align(Alignment.BottomEnd))
        }
        if (elsewhere && drawn != null) {
            Badge(Icons.Default.CloudQueue, Modifier.align(Alignment.TopEnd))
        }
        if (picked == true) {
            Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.primary.copy(alpha = 0.35f)))
            Badge(Icons.Default.Check, Modifier.align(Alignment.TopStart))
        }
    }
}

@Composable
private fun Badge(icon: ImageVector, modifier: Modifier) {
    Icon(
        icon,
        null,
        modifier.padding(4.dp).background(Color.Black.copy(alpha = 0.45f), CircleShape).padding(2.dp).size(16.dp),
        Color.White,
    )
}

/** `202612` as "December 2026", in the application's language. */
internal fun monthName(id: Int, locale: Locale): String {
    val first = java.util.GregorianCalendar(java.util.TimeZone.getTimeZone("UTC")).apply {
        clear()
        set(id / 100, id % 100 - 1, 1)
    }
    return written("LLLLyyyy", first.time, locale).replaceFirstChar { it.titlecase(locale) }
}

/** The day and hour a photo was taken, on the clock of the place. */
internal fun takenOn(taken: Long, locale: Locale): String =
    written("EEEdMMMyyyyHHmm", java.util.Date(taken * 1000), locale)

private fun written(fields: String, at: java.util.Date, locale: Locale): String =
    java.text.SimpleDateFormat(android.text.format.DateFormat.getBestDateTimePattern(locale, fields), locale)
        .apply { timeZone = java.util.TimeZone.getTimeZone("UTC") }
        .format(at)
