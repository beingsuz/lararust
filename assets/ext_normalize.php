<?php

if (!function_exists('lararust_normalize')) {
    function lararust_normalize($value)
    {
        if ($value instanceof Illuminate\Database\Eloquent\Model) {
            return ['__model' => get_class($value), 'attributes' => lararust_normalize($value->attributesToArray())];
        }
        if ($value instanceof Illuminate\Support\Collection) {
            return lararust_normalize($value->all());
        }
        if ($value instanceof Carbon\Carbon) {
            return $value->toJSON();
        }
        if ($value instanceof Illuminate\Http\JsonResponse) {
            return ['__json' => lararust_normalize(json_decode($value->getContent(), true)), '__status' => $value->getStatusCode()];
        }
        if ($value instanceof Illuminate\Http\RedirectResponse) {
            return ['__redirect' => $value->getTargetUrl()];
        }
        if ($value instanceof stdClass) {
            return ['__object' => lararust_normalize(get_object_vars($value))];
        }
        if ($value instanceof Illuminate\Contracts\View\View) {
            return ['__view' => $value->name()];
        }
        if ($value instanceof Illuminate\Support\HtmlString) {
            return ['__html' => $value->toHtml()];
        }
        if ($value instanceof BackedEnum) {
            return $value->value;
        }
        if (is_array($value)) {
            return array_map('lararust_normalize', $value);
        }
        if (is_object($value)) {
            return ['__class' => get_class($value)];
        }
        if (is_float($value)) {
            return ['__float' => var_export($value, true)];
        }
        return $value;
    }
}

if (!function_exists('lararust_http_request')) {
    function lararust_http_request($request)
    {
        $headers = [];
        foreach ($request->headers() as $name => $values) {
            $lower = strtolower($name);
            if (in_array($lower, ['user-agent', 'content-length', 'host'], true)) {
                continue;
            }
            $headers[$lower] = implode(', ', $values);
        }
        ksort($headers);
        return ['method' => $request->method(), 'url' => $request->url(), 'headers' => (object) $headers, 'body' => $request->body()];
    }
}
