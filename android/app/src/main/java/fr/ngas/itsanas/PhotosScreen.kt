package fr.ngas.itsanas

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.BrokenImage
import androidx.compose.material.icons.filled.CloudQueue
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.Image
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.PhonelinkErase
import androidx.compose.material.icons.filled.PhotoLibrary
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Settings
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
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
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
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import java.util.Locale

/** What the menu of the photos opens. */
private enum class Tool { OFFLOAD, ALIKE }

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
            preferences(context).edit().remove(KEPT).commit()
        }
    }
}

/**
 * The open account: its photos or its files. The photos first for who has some and never
 * said otherwise; the files when another application shares some in, which they take.
 */
@Composable
internal fun Home(shared: List<android.net.Uri>, onTaken: () -> Unit, onSettings: () -> Unit, complain: (String) -> Unit) {
    val context = LocalContext.current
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
        HomeView.PHOTOS -> PhotosScreen(library, { library = it }, grid, onSettings, bar, complain)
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

@OptIn(ExperimentalMaterial3Api::class)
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
    var menu by remember { mutableStateOf(false) }

    suspend fun load() = try {
        onLibrary(Photos.library())
    } catch (left: CancellationException) {
        throw left
    } catch (error: Exception) {
        complain(error.message ?: "could not read the account")
    }

    val importing by PhoneFolder.importing.collectAsState()
    // Read again on the way in, and when the phone's own folders were copied.
    LaunchedEffect(importing.running) { load() }

    Box(Modifier.fillMaxSize()) {
        Scaffold(
            bottomBar = bottomBar,
            topBar = {
                TopAppBar(
                    title = {
                        Column {
                            Text(stringResource(R.string.photos_title), maxLines = 1)
                            library?.takeIf { it.photos.isNotEmpty() }?.let {
                                Text(
                                    stringResource(R.string.photos_count, it.photos.size),
                                    Modifier.testTag("photos-count"),
                                    style = MaterialTheme.typography.labelSmall,
                                )
                            }
                        }
                    },
                    actions = {
                        IconButton({
                            scope.launch {
                                busy = true
                                try {
                                    round(context)
                                    load()
                                } catch (left: CancellationException) {
                                    throw left
                                } catch (error: Exception) {
                                    complain(error.message ?: "the round failed")
                                } finally {
                                    busy = false
                                }
                            }
                        }) { Icon(Icons.Default.Refresh, stringResource(R.string.files_sync)) }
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
                                        tool = Tool.OFFLOAD
                                    },
                                    Modifier.testTag("photos-offload"),
                                    { Icon(Icons.Default.PhonelinkErase, null) },
                                )
                                DropdownMenuItem(
                                    { Text(stringResource(R.string.alike_title)) },
                                    {
                                        menu = false
                                        tool = Tool.ALIKE
                                    },
                                    Modifier.testTag("photos-alike"),
                                    { Icon(Icons.Default.PhotoLibrary, null) },
                                )
                            }
                        }
                    },
                )
            },
        ) { padding ->
            Column(Modifier.padding(padding).fillMaxSize()) {
                if (busy) LinearProgressIndicator(Modifier.fillMaxWidth().padding(8.dp))
                when {
                    library == null -> Centred { CircularProgressIndicator() }
                    library.photos.isEmpty() -> Centred {
                        Text(
                            stringResource(R.string.photos_empty),
                            Modifier.padding(32.dp).testTag("photos-empty"),
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    }
                    else -> Grid(library, grid) { opened = it.path }
                }
            }
        }
        val path = opened
        if (path != null && library != null) {
            PhotoView(
                photos = library.photos,
                first = remember { library.photos.indexOfFirst { it.path == path }.coerceAtLeast(0) },
                onChanged = { load() },
                onClose = { changed ->
                    opened = null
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
}

/** A month and its photos, then the one before. Only what is on the screen is drawn. */
@Composable
private fun Grid(library: Library, state: LazyGridState, onOpen: (Photo) -> Unit) {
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
                Cell(photo, locale) { onOpen(photo) }
            }
        }
    }
}

@Composable
private fun Cell(photo: Photo, locale: Locale, onOpen: () -> Unit) {
    val context = LocalContext.current
    var picture by remember(photo.key, photo.where) { mutableStateOf(Thumbs.ready(photo)) }
    var fails by remember(photo.key, photo.where) { mutableStateOf(Thumbs.fails(photo)) }
    LaunchedEffect(photo.key, photo.where) {
        if (picture == null) {
            picture = Thumbs.of(context, photo)
            fails = Thumbs.fails(photo)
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
            .clickable(onClick = onOpen)
            .semantics { contentDescription = said }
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
