<?php

namespace Cases;

class NavMarker
{
    public static function mark(array $routes, string $current): array
    {
        foreach ($routes as &$route) {
            if (isset($route['route']) && !isset($route['url'])) {
                $route['url'] = '/' . $route['route'];
            }
            if (isset($route['children'])) {
                foreach ($route['children'] as &$child) {
                    if (isset($child['route']) && !isset($child['url'])) {
                        $child['url'] = '/' . $child['route'];
                    }
                    $child['active'] = self::isActive($child, $current);
                    if (isset($child['icon'])) {
                        $child['icon'] .= $child['active'] ? '-fill' : '-line';
                    }
                }
            }
            $route['active'] = self::isActive($route, $current);
            if (isset($route['icon'])) {
                $route['icon'] .= $route['active'] ? '-fill' : '-line';
            }
        }
        return $routes;
    }

    private static function isActive(array $route, string $current): bool
    {
        if (($route['url'] ?? '') === $current) {
            return true;
        }
        if (!empty($route['children'])) {
            foreach ($route['children'] as $child) {
                if (($child['url'] ?? '') === $current) {
                    return true;
                }
            }
        }
        return false;
    }
}

class ForeachRefNested
{
    public function run()
    {
        $routes = [
            ['route' => 'home', 'icon' => 'ri-home-2'],
            ['route' => 'shop', 'icon' => 'ri-shop', 'children' => [['route' => 'a', 'icon' => 'x'], ['route' => 'b']]],
        ];
        return [NavMarker::mark($routes, '/home'), NavMarker::mark($routes, '/b')];
    }
}
