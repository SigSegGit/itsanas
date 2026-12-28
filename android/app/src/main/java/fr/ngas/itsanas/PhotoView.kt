package fr.ngas.itsanas

import android.content.Context
import android.graphics.Bitmap
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.CloudUpload
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.SaveAlt
import androidx.compose.material.icons.filled.Share
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.filled.StarBorder
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Snackbar
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.max

private const val CLOSEST = 6f

/**
 * One photo on the whole screen, the next a swipe away, on black whatever the theme. The
 * one [first] opened is fetched when it is elsewhere; those swiped to as well, except a
 * film, and except on a connection charged by the gigabyte, which ask first.
 */
@Composable
internal fun PhotoView(
    photos: List<Photo>,
    first: Int,
    favourites: Set<String>,
    onChanged: suspend () -> Unit,
    onClose: (changed: Boolean) -> Unit,
    complain: (String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }
    // Fetched since the screen opened: the list hears of it once this is closed.
    val fetched = remember { mutableStateMapOf<String, Photo>() }
    val opened = remember { photos.getOrNull(first)?.path }
    var bars by remember { mutableStateOf(true) }
    // How many were put back in the phone's folders: where each is has changed.
    var placed by remember { mutableIntStateOf(0) }
    var busy by remember { mutableStateOf(false) }
    var details by remember { mutableStateOf<Photo?>(null) }
    var doomed by remember { mutableStateOf<Photo?>(null) }
    val pager = rememberPagerState(first) { photos.size }

    fun close() = onClose(fetched.isNotEmpty())
    BackHandler(onBack = ::close)
    LaunchedEffect(photos.isEmpty()) { if (photos.isEmpty()) onClose(false) }
    LightBars()

    fun act(otherwise: String, what: suspend () -> Unit) {
        scope.launch {
            busy = true
            try {
                what()
            } catch (left: CancellationException) {
                throw left
            } catch (error: Exception) {
                complain(error.message ?: otherwise)
            } finally {
                busy = false
            }
        }
    }

    Box(Modifier.fillMaxSize().background(Color.Black).testTag("photo-view")) {
        HorizontalPager(pager, Modifier.fillMaxSize(), key = { photos[it].path }) { page ->
            val photo = photos[page].let { fetched[it.path] ?: it }
            OnePhoto(
                photo,
                looked = pager.settledPage == page,
                asked = photo.path == opened,
                onTap = { bars = !bars },
                onFetched = { fetched[it.path] = it },
                onPlay = { act("could not open it") { share(context, Account.openable(context, photo.known)) } },
            )
        }
        val current = photos.getOrNull(pager.currentPage)?.let { fetched[it.path] ?: it }
        if (bars && current != null) {
            Top(current, Modifier.align(Alignment.TopCenter), ::close)
            Row(
                Modifier
                    .align(Alignment.BottomCenter)
                    .fillMaxWidth()
                    .background(Color.Black.copy(alpha = 0.5f))
                    .navigationBarsPadding()
                    .padding(vertical = 4.dp),
                horizontalArrangement = Arrangement.SpaceEvenly,
            ) {
                Act(Icons.Default.Share, R.string.file_share, "photo-share", !busy) {
                    act("could not share it") { send(context, Account.openable(context, current.known)) }
                }
                current.moving?.let { film ->
                    Act(Icons.Default.PlayArrow, R.string.photo_play, "photo-moving", !busy) {
                        act("could not open it") { share(context, Account.openable(context, film)) }
                    }
                }
                if (current.where == Photo.Where.STORE) {
                    Act(Icons.Default.CloudUpload, R.string.file_free, "photo-free", !busy) {
                        act("could not free it") {
                            val answer = withContext(Dispatchers.IO) { org.json.JSONObject(Native.release(current.path)) }
                            if (answer.optBoolean("freed")) {
                                fetched.remove(current.path)
                                onChanged()
                            }
                            scope.launch { snackbar.showSnackbar(answer.getString("said")) }
                        }
                    }
                }
                val back by produceState<String?>(null, current.path, current.where, placed) {
                    value = null
                    value = withContext(Dispatchers.IO) { Offload.home(context, current) }
                }
                back?.let { home ->
                    Act(Icons.Default.SaveAlt, R.string.photo_back, "photo-put-back", !busy) {
                        act("could not write it") {
                            try {
                                PhoneFolder.alone { PhoneFolder.restore(context, current.path, home) }
                                placed++
                                onChanged()
                            } catch (refused: SecurityException) {
                                val folder = home.substringBefore('/')
                                scope.launch { snackbar.showSnackbar(context.getString(R.string.offload_locked, folder)) }
                            }
                        }
                    }
                }
                val starred = current.path in favourites
                Act(
                    if (starred) Icons.Default.Star else Icons.Default.StarBorder,
                    if (starred) R.string.photo_unstar else R.string.photo_star,
                    if (starred) "photo-unstar" else "photo-star",
                    !busy,
                ) {
                    act("could not keep it") {
                        val one = listOf(current.path)
                        if (starred) Albums.remove(Albums.FAVOURITES, one) else Albums.add(Albums.FAVOURITES, one)
                        onChanged()
                    }
                }
                Act(Icons.Default.Info, R.string.photo_details, "photo-details", true) { details = current }
                Act(Icons.Default.Delete, R.string.file_delete, "photo-delete", !busy) {
                    scope.launch {
                        runCatching { Trash.readRules() }
                        doomed = current
                    }
                }
            }
        }
        if (busy) CircularProgressIndicator(Modifier.align(Alignment.Center), Color.White)
        SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(bottom = 64.dp)) { Snackbar(it) }
    }

    details?.let { Details(it) { details = null } }
    doomed?.let { photo ->
        DeleteDialog(listOf(photo.known), { doomed = null }, photo.also.isNotEmpty()) {
            doomed = null
            act("could not delete it") {
                if ("waiting" in Trash.putMany(photo.paths)) complain(context.getString(R.string.delete_waiting))
                fetched.remove(photo.path)
                onChanged()
            }
        }
    }
}

/** The clock and the battery, white over the black, and as they were afterwards. */
@Composable
private fun LightBars() {
    val window = (LocalContext.current as? android.app.Activity)?.window ?: return
    DisposableEffect(window) {
        val bars = WindowCompat.getInsetsController(window, window.decorView)
        val (status, navigation) = bars.isAppearanceLightStatusBars to bars.isAppearanceLightNavigationBars
        bars.isAppearanceLightStatusBars = false
        bars.isAppearanceLightNavigationBars = false
        onDispose {
            bars.isAppearanceLightStatusBars = status
            bars.isAppearanceLightNavigationBars = navigation
        }
    }
}

@Composable
private fun Top(photo: Photo, modifier: Modifier, onBack: () -> Unit) {
    Row(
        modifier.fillMaxWidth().background(Color.Black.copy(alpha = 0.5f)).statusBarsPadding().padding(4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(onBack, Modifier.testTag("photo-back")) {
            Icon(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back), tint = Color.White)
        }
        Column(Modifier.weight(1f).padding(end = 12.dp)) {
            Text(
                takenOn(photo.taken, LocalConfiguration.current.locales[0]),
                color = Color.White,
                style = MaterialTheme.typography.titleSmall,
            )
            Text(
                photo.name,
                Modifier.testTag("photo-name"),
                color = Color.White.copy(alpha = 0.8f),
                style = MaterialTheme.typography.labelSmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun Act(icon: ImageVector, name: Int, tag: String, enabled: Boolean, onClick: () -> Unit) {
    IconButton(onClick, Modifier.testTag(tag), enabled) {
        Icon(icon, stringResource(name), tint = Color.White.copy(alpha = if (enabled) 1f else 0.4f))
    }
}

/** Where one photo stands on its way to the screen. */
private sealed interface Stand {
    data object Reading : Stand
    data object Fetching : Stand

    /** Elsewhere, and not to be fetched without a word. */
    data object Asks : Stand
    class Drawn(val picture: Bitmap) : Stand

    /** Nobody who has it answered; [why] in the library's own words. */
    class Unreached(val why: String) : Stand
    data object Undrawable : Stand
}

private suspend fun stand(context: Context, photo: Photo, side: Int): Stand = withContext(Dispatchers.IO) {
    try {
        Stand.Drawn(Pictures.whole(context, photo, side))
    } catch (error: Exception) {
        Stand.Undrawable
    } catch (memory: OutOfMemoryError) {
        Stand.Undrawable
    }
}

@Composable
private fun OnePhoto(
    photo: Photo,
    looked: Boolean,
    asked: Boolean,
    onTap: () -> Unit,
    onFetched: (Photo) -> Unit,
    onPlay: () -> Unit,
) {
    val context = LocalContext.current
    val screen = LocalConfiguration.current
    val side = remember(screen) {
        val dots = max(screen.screenWidthDp, screen.screenHeightDp) * context.resources.displayMetrics.density
        (dots * 1.5f).toInt().coerceIn(1024, 4096)
    }
    var small by remember(photo.key) { mutableStateOf(Thumbs.ready(photo)) }
    var stand by remember(photo.key) { mutableStateOf<Stand>(Stand.Reading) }
    // Asked again, by the button: 0 until then.
    var tries by remember(photo.key) { mutableIntStateOf(0) }

    LaunchedEffect(photo.key, photo.where) { small = Thumbs.of(context, photo) }
    LaunchedEffect(photo.key, photo.where, looked, tries) {
        if (stand is Stand.Drawn) return@LaunchedEffect
        if (photo.where != Photo.Where.ELSEWHERE) {
            stand = stand(context, photo, side)
            return@LaunchedEffect
        }
        if (!looked) return@LaunchedEffect
        val freely = asked || !withContext(Dispatchers.IO) { Vault.metered(context) }
        if (tries == 0 && (photo.film || !freely)) {
            stand = Stand.Asks
            return@LaunchedEffect
        }
        stand = Stand.Fetching
        try {
            onFetched(Photos.fetch(photo))
        } catch (left: CancellationException) {
            throw left
        } catch (error: Exception) {
            stand = Stand.Unreached(error.message.orEmpty())
        }
    }

    // One box: the pager puts what a page draws side by side, and the second off the screen.
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Zoomed(reset = !looked, onTap = onTap) {
            val picture = (stand as? Stand.Drawn)?.picture ?: small
            if (picture != null) {
                Image(
                    remember(picture) { picture.asImageBitmap() },
                    photo.name,
                    Modifier.fillMaxSize().testTag(if (stand is Stand.Drawn) "photo-whole" else "photo-small"),
                    contentScale = ContentScale.Fit,
                )
            }
        }
        Said(photo, stand, onFetch = { tries += 1 })
        if (photo.film && photo.where != Photo.Where.ELSEWHERE) {
            IconButton(
                onPlay,
                Modifier.size(72.dp).background(Color.Black.copy(alpha = 0.5f), CircleShape).testTag("photo-play"),
            ) {
                Icon(Icons.Default.PlayArrow, stringResource(R.string.photo_play), Modifier.size(48.dp), Color.White)
            }
        }
    }
}

/** What is said over a photo that is not drawn yet, or cannot be. */
@Composable
private fun Said(photo: Photo, stand: Stand, onFetch: () -> Unit) {
    val line = when (stand) {
        is Stand.Drawn -> return
        Stand.Reading -> null
        Stand.Fetching -> stringResource(R.string.photo_fetching)
        Stand.Asks -> stringResource(R.string.photo_asks)
        is Stand.Unreached -> stringResource(R.string.photo_unreached)
        // A film has its button, and the phone's player may know it.
        Stand.Undrawable -> if (photo.film) return else stringResource(R.string.photo_undrawable)
    }
    Column(
        Modifier
            .padding(24.dp)
            .background(Color.Black.copy(alpha = 0.6f), MaterialTheme.shapes.medium)
            .padding(16.dp)
            .widthIn(max = 320.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (stand == Stand.Fetching || stand == Stand.Reading) CircularProgressIndicator(color = Color.White)
        if (line != null) {
            Text(line, Modifier.testTag("photo-said"), Color.White, textAlign = TextAlign.Center)
        }
        if (stand is Stand.Unreached && stand.why.isNotBlank()) {
            Text(
                stand.why,
                color = Color.White.copy(alpha = 0.6f),
                style = MaterialTheme.typography.labelSmall,
                textAlign = TextAlign.Center,
            )
        }
        if (stand == Stand.Asks || stand is Stand.Unreached) {
            Button(onFetch, Modifier.testTag("photo-fetch")) {
                Text(stringResource(R.string.photo_fetch, humanSize(photo.size)))
            }
        }
    }
}

/**
 * Two fingers or two taps bring the picture closer, one finger then moves it. At its own
 * size one finger is the pager's, which goes to the next photo.
 */
@Composable
private fun Zoomed(reset: Boolean, onTap: () -> Unit, content: @Composable () -> Unit) {
    var scale by remember { mutableFloatStateOf(1f) }
    var shift by remember { mutableStateOf(Offset.Zero) }
    LaunchedEffect(reset) {
        if (reset) {
            scale = 1f
            shift = Offset.Zero
        }
    }

    // About [at], which stays under the finger, and never past the picture's edge.
    fun move(size: IntSize, at: Offset, zoom: Float, pan: Offset) {
        val next = (scale * zoom).coerceIn(1f, CLOSEST)
        val from = at - Offset(size.width / 2f, size.height / 2f)
        val moved = from - (from - shift) * (next / scale) + pan
        val most = Offset(size.width * (next - 1) / 2, size.height * (next - 1) / 2)
        scale = next
        shift = Offset(moved.x.coerceIn(-most.x, most.x), moved.y.coerceIn(-most.y, most.y))
    }

    Box(
        Modifier
            .fillMaxSize()
            .testTag("photo-zoom")
            .pointerInput(Unit) {
                detectTapGestures(
                    onTap = { onTap() },
                    onDoubleTap = { at -> move(size, at, if (scale > 1f) 1f / scale else 2.5f, Offset.Zero) },
                )
            }
            .pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    do {
                        val event = awaitPointerEvent()
                        val fingers = event.changes.count { it.pressed }
                        if (fingers >= 2 || (fingers == 1 && scale > 1f)) {
                            // Of a finger just laid there is no movement to read yet.
                            val at = event.calculateCentroid()
                            if (at != Offset.Unspecified) move(size, at, event.calculateZoom(), event.calculatePan())
                            event.changes.forEach { if (it.position != it.previousPosition) it.consume() }
                        }
                    } while (event.changes.any { it.pressed })
                }
            }
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
                translationX = shift.x
                translationY = shift.y
            },
    ) { content() }
}

@Composable
private fun Details(photo: Photo, onClose: () -> Unit) {
    val locale = LocalConfiguration.current.locales[0]
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(photo.name, style = MaterialTheme.typography.titleMedium) },
        text = {
            Column(Modifier.testTag("photo-details-body"), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(takenOn(photo.taken, locale))
                Text(humanSize(photo.size))
                photo.path.substringBeforeLast('/', "").takeIf { it.isNotEmpty() }?.let {
                    Text(stringResource(R.string.photo_folder, it))
                }
                Text(
                    stringResource(
                        when (photo.where) {
                            Photo.Where.STORE -> R.string.photo_in_store
                            Photo.Where.LIBRARY -> R.string.photo_in_library
                            Photo.Where.ELSEWHERE -> R.string.photo_elsewhere
                        },
                    ),
                )
            }
        },
        confirmButton = { TextButton(onClose) { Text(stringResource(R.string.close)) } },
    )
}
