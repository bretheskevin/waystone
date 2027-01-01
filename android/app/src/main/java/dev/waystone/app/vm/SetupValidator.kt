package dev.waystone.app.vm

object SetupValidator {
    const val URL_ERROR = "Enter a valid http(s) server URL"

    fun isValidServerUrl(url: String): Boolean {
        val trimmed = url.trim()
        val withoutScheme = when {
            trimmed.startsWith("https://") -> trimmed.removePrefix("https://")
            trimmed.startsWith("http://") -> trimmed.removePrefix("http://")
            else -> return false
        }
        return withoutScheme.isNotBlank() && !withoutScheme.startsWith("/")
    }

    fun validateForm(serverUrl: String): String? = if (isValidServerUrl(serverUrl)) null else URL_ERROR
}
