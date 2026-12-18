<?php
foreach (['title' => 'Default', 'size' => 'md'] as $__key => $__value) {
    $$__key = $$__key ?? $__value;
}
$rendered = strtoupper($title) . '/' . $size . '/' . $name;
$extra = compact('title', 'size');
